+++
title = "sunspec-kit"
template = "index.html"

[[extra.faq]]
q = "What is sunspec-kit?"
a = "A Rust library for SunSpec, the information models inverters, batteries and meters expose over Modbus: it finds the models on a device, decodes them with their scale factors, and builds DER control writes, without doing any I/O itself."

[[extra.faq]]
q = "Can I use sunspec-kit today?"
a = "Not yet. Version 0.0.1 reserves the name; the first release brings discovery, decoding and the DER controls. The status page says what exists."

[[extra.faq]]
q = "How does it relate to the sunspec crate?"
a = "It is an independent implementation. sunspec-kit is sans-I/O and works with any Modbus client, `modbus-kit` included; the existing `sunspec` crate is built around tokio and tokio-modbus."
+++
