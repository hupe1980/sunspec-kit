+++
title = "Security"
description = "What sunspec-kit guarantees on hostile registers and before a write, and how to deploy it: reversion timers, indeterminate outcomes, TLS with roles."
weight = 60

[extra]
head_title = "SunSpec Modbus security: safe writes, TLS"
+++

A SunSpec device is two things at once: an input you cannot trust (its registers are
whatever it, or whatever sits on the network, says), and a machine whose output power
your writes change. sunspec-kit is built for both.

## On any input

- **No panics.** Decoding, discovery and planning contain no indexing, `unwrap` or
  `panic`; clippy denies them outside tests. Property tests feed arbitrary register images.
- **Bounded work.** Discovery reads at most three probes plus one header per model, and
  stops at the model budget (64 by default). A model's layout costs at most its length `L`,
  whatever counts it declares.
- **No plausible wrong values.** A not-implemented value, a missing or out-of-range scale
  factor, or a register outside the published model is an error that names the model,
  point and address, never a number.
- **Text is text.** Strings from the device are escaped when displayed, so a name cannot
  inject control characters into a terminal or a log.

## Before and while writing

- **Checked plans.** Every value is checked against the point's type, range, scale factor
  and access before anything is sent; nothing is sent if any point is refused.
- **Verified by re-read**, including the scale factors the encoding used and the model
  at the address. A curve is verified only once the device reports it adopted and the
  active curve holds it; acknowledged writes to a stored curve are not enough.
- **Adoption changes only what you set.** Settings of a curve you do not give are copied
  from the active curve, never left to stale contents of the stored slot.
- **No retries.** A write whose effect is unknown is `Indeterminate`. Verify before acting again: a
  blind retry can apply a setting twice, or a stale one late.
- **Limits round down**, never above what you asked for.
- **Reversion.** Set `revert_after` on every control a controller renews: if the controller
  crashes or loses the network, the device returns to its default. A timer left by an earlier
  control is cleared, so it cannot end a new one.

## Deploying

Modbus has no authentication of its own: anything that reaches the port can write. Keep
devices on a network segment only the controller reaches.

Where the device supports it, use Secure SunSpec Modbus (SunSpec Alliance, 2025): Modbus
over TLS on port 802 with mutual X.509 authentication and a role in the controller's
certificate that limits what it may write. [Transports](@/docs/transports.md#secure-sunspec-modbus)
shows the setup with modbus-kit and rustls. Three things matter for safety:

- **Trust only the deployment's CA** for the device certificate. A controller that accepts
  any certificate sends its controls to whoever answers, and believes the read-back. The
  repository's TLS test checks that a device certificate from another CA fails before any
  request is sent.
- **Set a read timeout on the socket beneath TLS**, or a silent device blocks the thread
  that runs the control loop.
- **Give the controller the least role it needs**: `GridServiceSunSpec` for curtailment and
  setpoints, never `SuperAdministratorSunSpec` for routine operation. A refusal arrives as
  exception 01 and is reported as possibly a role refusal; discovery does not take it for
  the end of the model chain.

## Reporting

See the repository's security policy: report vulnerabilities privately through GitHub
security advisories.
