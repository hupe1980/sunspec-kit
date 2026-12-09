//! Secure SunSpec Modbus end to end: mutual TLS with rustls, a controller certificate carrying
//! its role (OID 1.3.6.1.4.1.50316.802.1, `UTF8String`; Secure SunSpec Modbus Specification
//! v1.0, SunSpec Alliance, 2025, SunSpecTCP-28..31), modbus-kit's `TcpClient` and `TcpServer`
//! on either side, and a simulated device that authorizes writes by role and refuses with
//! exception 01 (SunSpecTCP-40). The transports guide's TLS setup is taken from this file.
#![allow(clippy::cast_possible_truncation)] // fixture registers are 16-bit by construction

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use modbus_kit::server::Handler;
use modbus_kit::{Exception, Span, TcpClient, TcpServer, UnitId, pdu::Words};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, CustomExtension, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::{cipher_suite, default_provider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::version::{TLS12, TLS13};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, DistinguishedName, RootCertStore, ServerConfig,
    ServerConnection, SignatureScheme, StreamOwned, SupportedCipherSuite, SupportedProtocolVersion,
};
use sunspec_kit::{Device, DeviceError, Image, Model, PowerLimit, Quantity, StepOutcome};

/// The Modbus.org role extension (SunSpecTCP-29).
const ROLE_OID: [u64; 9] = [1, 3, 6, 1, 4, 1, 50316, 802, 1];

/// Roles that may write commanded DER functions (Secure SunSpec Modbus v1.0 §3.2).
const MAY_CONTROL: [&str; 2] = ["GridServiceSunSpec", "SuperAdministratorSunSpec"];

/// A throwaway PKI: a CA, the device's certificate and the controller's, with its role.
/// rcgen generates ECDSA P-256 keys, as the required cipher suites expect (§3.1).
struct Pki {
    ca: CertificateDer<'static>,
    device: (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>),
    controller: (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>),
}

fn pki(role: &str) -> Pki {
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::DigitalSignature];
    let ca = CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
    let leaf = |names: Vec<String>, usage, role: Option<&str>| {
        let mut params = CertificateParams::new(names).unwrap();
        params.extended_key_usages = vec![usage];
        if let Some(role) = role {
            let mut utf8 = vec![0x0C, u8::try_from(role.len()).unwrap()]; // UTF8String
            utf8.extend_from_slice(role.as_bytes());
            params.custom_extensions.push(CustomExtension::from_oid_content(&ROLE_OID, utf8));
        }
        let key = KeyPair::generate().unwrap();
        let cert = params.signed_by(&key, &ca).unwrap();
        (vec![cert.der().clone()], PrivatePkcs8KeyDer::from(key.serialize_der()).into())
    };
    Pki {
        ca: ca.der().clone(),
        device: leaf(vec!["localhost".into()], ExtendedKeyUsagePurpose::ServerAuth, None),
        controller: leaf(vec![], ExtendedKeyUsagePurpose::ClientAuth, Some(role)),
    }
}

fn roots(ca: &CertificateDer<'static>) -> Arc<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.add(ca.clone()).unwrap();
    Arc::new(roots)
}

/// The role in a client certificate, if it carries exactly one `UTF8String` (SunSpecTCP-30, -31).
fn role_of(cert: &CertificateDer<'_>) -> Option<String> {
    let (_, cert) = x509_parser::parse_x509_certificate(cert).ok()?;
    let ext = cert.extensions().iter().find(|e| e.oid.to_id_string() == "1.3.6.1.4.1.50316.802.1")?;
    match ext.value {
        [0x0C, len, text @ ..] if usize::from(*len) == text.len() => String::from_utf8(text.to_vec()).ok(),
        _ => None,
    }
}

/// `WebPKI` client verification that also extracts the role (SunSpecTCP-39) for the device.
#[derive(Debug)]
struct RoleVerifier {
    inner: Arc<dyn ClientCertVerifier>,
    role: Arc<Mutex<Option<String>>>,
}

impl ClientCertVerifier for RoleVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        self.inner.root_hint_subjects()
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        self.inner.verify_client_cert(end_entity, intermediates, now)?;
        *self.role.lock().unwrap() = role_of(end_entity);
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// A SunSpec device that reads for every role and writes only for roles that may control;
/// any other request is refused with 01 (SunSpecTCP-32, -40). It counts what reached it.
struct SecureSim {
    image: Image,
    role: Arc<Mutex<Option<String>>>,
    requests: Arc<Mutex<usize>>,
}

impl Handler for SecureSim {
    fn read_holding_registers(&mut self, _: UnitId, span: Span, out: &mut [u16]) -> Result<(), Exception> {
        *self.requests.lock().unwrap() += 1;
        if self.role.lock().unwrap().is_none() {
            return Err(Exception::IllegalFunction);
        }
        let words = self
            .image
            .read(sunspec_kit::Read { address: span.address(), count: span.count() })
            .ok_or(Exception::IllegalDataAddress)?;
        out.copy_from_slice(&words);
        Ok(())
    }

    fn write_registers(&mut self, _: UnitId, address: u16, values: Words<'_>) -> Result<(), Exception> {
        *self.requests.lock().unwrap() += 1;
        let role = self.role.lock().unwrap().clone();
        if !role.is_some_and(|r| MAY_CONTROL.contains(&r.as_str())) {
            return Err(Exception::IllegalFunction);
        }
        let words: Vec<u16> = values.iter().collect();
        self.image
            .read(sunspec_kit::Read { address, count: words.len() as u16 })
            .ok_or(Exception::IllegalDataAddress)?;
        self.image.write(address, &words);
        Ok(())
    }
}

fn inverter() -> Image {
    let mut inverter = Model::blank(103, 0).unwrap();
    inverter.set("W_SF", 0).unwrap();
    inverter.set("W", 4200).unwrap();
    let mut der = Model::blank(704, 0).unwrap();
    der.set("WMaxLimPct_SF", -1).unwrap();
    Image::sunspec(40_000, &[Model::blank(1, 0).unwrap().words(), inverter.words(), der.words()])
}

/// A device on loopback speaking Modbus/TCP Security with `pki`'s device certificate.
fn secure_device(pki: &Pki) -> (SocketAddr, Arc<Mutex<usize>>) {
    secure_device_with(pki, ServerConfig::builder())
}

/// A constrained device: one protocol version, only the AES-128-GCM suite Secure SunSpec
/// requires for it (§3.1; rustls has no CCM suites), records of at most 512 bytes
/// (SunSpecTCP-59, -60).
fn constrained_device(
    pki: &Pki,
    version: &'static SupportedProtocolVersion,
    suite: SupportedCipherSuite,
) -> SocketAddr {
    let provider = CryptoProvider { cipher_suites: vec![suite], ..default_provider() };
    let builder =
        ServerConfig::builder_with_provider(Arc::new(provider)).with_protocol_versions(&[version]).unwrap();
    secure_device_with(pki, builder).0
}

fn secure_device_with(
    pki: &Pki,
    builder: rustls::ConfigBuilder<ServerConfig, rustls::WantsVerifier>,
) -> (SocketAddr, Arc<Mutex<usize>>) {
    let role = Arc::new(Mutex::new(None));
    let requests = Arc::new(Mutex::new(0));
    let verifier = RoleVerifier {
        inner: WebPkiClientVerifier::builder(roots(&pki.ca)).build().unwrap(),
        role: Arc::clone(&role),
    };
    let (chain, key) = (pki.device.0.clone(), pki.device.1.clone_key());
    let mut config =
        builder.with_client_cert_verifier(Arc::new(verifier)).with_single_cert(chain, key).unwrap();
    config.max_fragment_size = Some(512);
    let config = Arc::new(config);
    let server = TcpServer::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let sim = Arc::new(Mutex::new(SecureSim { image: inverter(), role, requests: Arc::clone(&requests) }));
    thread::spawn(move || {
        server.serve_with(&sim, move |tcp| {
            let tls = ServerConnection::new(Arc::clone(&config)).map_err(io::Error::other)?;
            Ok(StreamOwned::new(tls, tcp))
        })
    });
    (addr, requests)
}

/// The controller's opener, as in the transports guide: trust only the deployment's CA,
/// present the controller certificate, and give the socket beneath TLS a read timeout.
fn opener(
    trusted_ca: &CertificateDer<'static>,
    pki: &Pki,
    addr: SocketAddr,
) -> impl FnMut() -> io::Result<StreamOwned<ClientConnection, TcpStream>> + Send + 'static {
    let (chain, key) = (pki.controller.0.clone(), pki.controller.1.clone_key());
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots(trusted_ca))
        .with_client_auth_cert(chain, key)
        .unwrap();
    config.max_fragment_size = Some(512); // records a constrained device accepts (SunSpecTCP-59)
    let config = Arc::new(config);
    move || {
        let tcp = TcpStream::connect(addr)?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_millis(100)))?; // required beneath TLS
        let name = "localhost".try_into().map_err(io::Error::other)?;
        let tls = ClientConnection::new(Arc::clone(&config), name).map_err(io::Error::other)?;
        Ok(StreamOwned::new(tls, tcp))
    }
}

#[test]
fn a_grid_service_controller_discovers_reads_and_curtails_over_mutual_tls() {
    let pki = pki("GridServiceSunSpec");
    let (addr, _) = secure_device(&pki);
    let mut device = Device::new(TcpClient::connect_with(opener(&pki.ca, &pki, addr), 1).unwrap());

    let inventory = device.discover().unwrap();
    assert!(inventory.is_complete(), "{inventory}");
    assert_eq!(inventory.models().iter().map(|m| m.id).collect::<Vec<_>>(), [1, 103, 704]);
    let inverter = device.read(inventory.find(103).unwrap()).unwrap();
    assert_eq!(inverter.quantity(Quantity::AcPower).unwrap().as_f64(), Some(4200.0));

    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).unwrap();
    assert!(report.is_verified(), "{report}");

    // A unit scope of the same TLS client is a transport too (a gateway's unit).
    let mut unit = Device::new(device.transport().unit(1));
    assert!(unit.discover().unwrap().is_complete());
}

#[test]
fn a_read_only_controller_is_refused_with_exception_01_and_told_why() {
    let pki = pki("ReadOnlySunSpec");
    let (addr, _) = secure_device(&pki);
    let mut device = Device::new(TcpClient::connect_with(opener(&pki.ca, &pki, addr), 1).unwrap());

    let inventory = device.discover().unwrap();
    assert!(inventory.is_complete(), "reading is every role's right: {inventory}");
    let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
    assert_eq!(report.steps, [StepOutcome::Refused(1), StepOutcome::NotSent]);
    assert!(!report.is_verified());
    assert!(!report.is_indeterminate());
    let shown = report.to_string();
    assert!(shown.contains("exception 01 (illegal function") && shown.contains("client's role"), "{shown}");
}

#[test]
fn a_device_certificate_from_another_ca_is_not_trusted() {
    let pki = pki("GridServiceSunSpec");
    let (addr, requests) = secure_device(&pki);
    let impostor_ca = self::pki("GridServiceSunSpec").ca; // the controller trusts another CA
    let mut device = Device::new(TcpClient::connect_with(opener(&impostor_ca, &pki, addr), 1).unwrap());

    assert!(matches!(device.discover(), Err(DeviceError::Transport(_))));
    assert_eq!(*requests.lock().unwrap(), 0, "no request reached the device");
}

#[test]
fn a_constrained_device_works_on_the_required_gcm_suites_with_512_byte_records() {
    let pki = pki("GridServiceSunSpec");
    for (version, suite) in [
        (&TLS12, cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256),
        (&TLS13, cipher_suite::TLS13_AES_128_GCM_SHA256),
    ] {
        let addr = constrained_device(&pki, version, suite);
        let mut device = Device::new(TcpClient::connect_with(opener(&pki.ca, &pki, addr), 1).unwrap());

        // Discovery reads up to 125 registers at once: a reply of 259 bytes fits one record.
        let inventory = device.discover().unwrap();
        assert!(inventory.is_complete(), "{inventory}");
        let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
        assert!(report.is_verified(), "{report}");
        let negotiated = device.transport().get_ref().conn.negotiated_cipher_suite();
        assert_eq!(negotiated.map(|s| s.suite()), Some(suite.suite()));
    }
}
