// Written by host-example/vectors.py with the standard Protocol Buffers
// library for Python. Do not edit: run the script again.

fn to_modem_vectors() -> Vec<(&'static str, ToModem)> {
    vec![
        ("0801120f0801120b6578616d706c6520312e30", ToModem { id: 1, cmd: Cmd::Hello { version: 1, client: "example 1.0".into() } }),
        ("08021200", ToModem { id: 2, cmd: Cmd::Hello { version: 0, client: String::new() } }),
        ("0803120f08ffffffff0f12074772c3bcc39f65", ToModem { id: 3, cmd: Cmd::Hello { version: 4294967295, client: "Grüße".into() } }),
        ("08041a070a055736414141", ToModem { id: 4, cmd: Cmd::Configure { my_call: "W6AAA".into(), key_lead_ms: 0, link_timeout_s: 0 } }),
        ("08051a021032", ToModem { id: 5, cmd: Cmd::Configure { my_call: String::new(), key_lead_ms: 50, link_timeout_s: 0 } }),
        ("08061a100a095645332d4142432f5010ac021878", ToModem { id: 6, cmd: Cmd::Configure { my_call: "VE3-ABC/P".into(), key_lead_ms: 300, link_timeout_s: 120 } }),
        ("08071a00", ToModem { id: 7, cmd: Cmd::Configure { my_call: String::new(), key_lead_ms: 0, link_timeout_s: 0 } }),
        ("080822020801", ToModem { id: 8, cmd: Cmd::Listen { enabled: true } }),
        ("08092200", ToModem { id: 9, cmd: Cmd::Listen { enabled: false } }),
        ("08072a090a054b374242421005", ToModem { id: 7, cmd: Cmd::Connect { to: "K7BBB".into(), tries: 5 } }),
        ("080a2a070a054b37424242", ToModem { id: 10, cmd: Cmd::Connect { to: "K7BBB".into(), tries: 0 } }),
        ("080b2a0310ac02", ToModem { id: 11, cmd: Cmd::Connect { to: String::new(), tries: 300 } }),
        ("080c32070a0568656c6c6f", ToModem { id: 12, cmd: Cmd::Data(vec![104, 101, 108, 108, 111]) }),
        ("080d3200", ToModem { id: 13, cmd: Cmd::Data(Vec::new()) }),
        ("080e32af020aac02030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5dce3eaf1f8ff060d141b222930373e454c535a61686f767d848b9299a0a7aeb5bcc3cad1d8dfe6edf4fb020910171e252c333a41484f565d646b727980878e959ca3aab1b8bfc6cdd4dbe2e9f0f7fe050c131a21282f363d444b525960676e757c838a91989fa6adb4bbc2c9d0d7dee5ecf3fa01080f161d242b323940474e555c636a71787f868d949ba2a9b0b7bec5ccd3dae1e8eff6fd040b121920272e353c434a51585f666d747b828990979ea5acb3bac1c8cfd6dde4ebf2f900070e151c232a31383f464d545b626970777e858c939aa1a8afb6bdc4cbd2d9e0e7eef5fc030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5dce3eaf1f8ff060d141b222930", ToModem { id: 14, cmd: Cmd::Data(vec![3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108, 115, 122, 129, 136, 143, 150, 157, 164, 171, 178, 185, 192, 199, 206, 213, 220, 227, 234, 241, 248, 255, 6, 13, 20, 27, 34, 41, 48, 55, 62, 69, 76, 83, 90, 97, 104, 111, 118, 125, 132, 139, 146, 153, 160, 167, 174, 181, 188, 195, 202, 209, 216, 223, 230, 237, 244, 251, 2, 9, 16, 23, 30, 37, 44, 51, 58, 65, 72, 79, 86, 93, 100, 107, 114, 121, 128, 135, 142, 149, 156, 163, 170, 177, 184, 191, 198, 205, 212, 219, 226, 233, 240, 247, 254, 5, 12, 19, 26, 33, 40, 47, 54, 61, 68, 75, 82, 89, 96, 103, 110, 117, 124, 131, 138, 145, 152, 159, 166, 173, 180, 187, 194, 201, 208, 215, 222, 229, 236, 243, 250, 1, 8, 15, 22, 29, 36, 43, 50, 57, 64, 71, 78, 85, 92, 99, 106, 113, 120, 127, 134, 141, 148, 155, 162, 169, 176, 183, 190, 197, 204, 211, 218, 225, 232, 239, 246, 253, 4, 11, 18, 25, 32, 39, 46, 53, 60, 67, 74, 81, 88, 95, 102, 109, 116, 123, 130, 137, 144, 151, 158, 165, 172, 179, 186, 193, 200, 207, 214, 221, 228, 235, 242, 249, 0, 7, 14, 21, 28, 35, 42, 49, 56, 63, 70, 77, 84, 91, 98, 105, 112, 119, 126, 133, 140, 147, 154, 161, 168, 175, 182, 189, 196, 203, 210, 217, 224, 231, 238, 245, 252, 3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108, 115, 122, 129, 136, 143, 150, 157, 164, 171, 178, 185, 192, 199, 206, 213, 220, 227, 234, 241, 248, 255, 6, 13, 20, 27, 34, 41, 48]) }),
        ("080f32070a0500ff800a00", ToModem { id: 15, cmd: Cmd::Data(vec![0, 255, 128, 10, 0]) }),
        ("08103a00", ToModem { id: 16, cmd: Cmd::Disconnect }),
        ("08114200", ToModem { id: 17, cmd: Cmd::Abort }),
        ("08124a00", ToModem { id: 18, cmd: Cmd::Identify }),
        ("4a00", ToModem { id: 0, cmd: Cmd::Identify }),
        ("08ffffffff0f4200", ToModem { id: 4294967295, cmd: Cmd::Abort }),
        ("0880013a00", ToModem { id: 128, cmd: Cmd::Disconnect }),
        ("0813", ToModem { id: 19, cmd: Cmd::Unknown }),
        ("", ToModem { id: 0, cmd: Cmd::Unknown }),
    ]
}

fn from_modem_vectors() -> Vec<(&'static str, FromModem)> {
    vec![
        ("0a1e08011213726174636865742d6d6f64656d20302e352e3018801020808001", FromModem::Welcome { version: 1, modem: "ratchet-modem 0.5.0".into(), max_payload: 2048, queue_limit: 16384 }),
        ("0a00", FromModem::Welcome { version: 0, modem: String::new(), max_payload: 0, queue_limit: 0 }),
        ("12020801", FromModem::Result { id: 1, error: Error::Ok, detail: String::new() }),
        ("120408021001", FromModem::Result { id: 2, error: Error::WrongState, detail: String::new() }),
        ("120408031002", FromModem::Result { id: 3, error: Error::BadArgument, detail: String::new() }),
        ("120408041003", FromModem::Result { id: 4, error: Error::QueueFull, detail: String::new() }),
        ("120408051004", FromModem::Result { id: 5, error: Error::Unsupported, detail: String::new() }),
        ("1218084d10011a126e6f2073657373696f6e206973206f70656e", FromModem::Result { id: 77, error: Error::WrongState, detail: "no session is open".into() }),
        ("1200", FromModem::Result { id: 0, error: Error::Ok, detail: String::new() }),
        ("1a00", FromModem::Status { state: State::Idle, peer: String::new(), listening: false }),
        ("1a0b080112054b374242421801", FromModem::Status { state: State::Calling, peer: "K7BBB".into(), listening: true }),
        ("1a09080212054b37424242", FromModem::Status { state: State::Connected, peer: "K7BBB".into(), listening: false }),
        ("1a0b080312054b374242421801", FromModem::Status { state: State::Closing, peer: "K7BBB".into(), listening: true }),
        ("1a021801", FromModem::Status { state: State::Idle, peer: String::new(), listening: true }),
        ("22070a054b37424242", FromModem::Connected { peer: "K7BBB".into(), incoming: false }),
        ("22090a0557364141411001", FromModem::Connected { peer: "W6AAA".into(), incoming: true }),
        ("2aaf020aac02030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5dce3eaf1f8ff060d141b222930373e454c535a61686f767d848b9299a0a7aeb5bcc3cad1d8dfe6edf4fb020910171e252c333a41484f565d646b727980878e959ca3aab1b8bfc6cdd4dbe2e9f0f7fe050c131a21282f363d444b525960676e757c838a91989fa6adb4bbc2c9d0d7dee5ecf3fa01080f161d242b323940474e555c636a71787f868d949ba2a9b0b7bec5ccd3dae1e8eff6fd040b121920272e353c434a51585f666d747b828990979ea5acb3bac1c8cfd6dde4ebf2f900070e151c232a31383f464d545b626970777e858c939aa1a8afb6bdc4cbd2d9e0e7eef5fc030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5dce3eaf1f8ff060d141b222930", FromModem::Data(vec![3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108, 115, 122, 129, 136, 143, 150, 157, 164, 171, 178, 185, 192, 199, 206, 213, 220, 227, 234, 241, 248, 255, 6, 13, 20, 27, 34, 41, 48, 55, 62, 69, 76, 83, 90, 97, 104, 111, 118, 125, 132, 139, 146, 153, 160, 167, 174, 181, 188, 195, 202, 209, 216, 223, 230, 237, 244, 251, 2, 9, 16, 23, 30, 37, 44, 51, 58, 65, 72, 79, 86, 93, 100, 107, 114, 121, 128, 135, 142, 149, 156, 163, 170, 177, 184, 191, 198, 205, 212, 219, 226, 233, 240, 247, 254, 5, 12, 19, 26, 33, 40, 47, 54, 61, 68, 75, 82, 89, 96, 103, 110, 117, 124, 131, 138, 145, 152, 159, 166, 173, 180, 187, 194, 201, 208, 215, 222, 229, 236, 243, 250, 1, 8, 15, 22, 29, 36, 43, 50, 57, 64, 71, 78, 85, 92, 99, 106, 113, 120, 127, 134, 141, 148, 155, 162, 169, 176, 183, 190, 197, 204, 211, 218, 225, 232, 239, 246, 253, 4, 11, 18, 25, 32, 39, 46, 53, 60, 67, 74, 81, 88, 95, 102, 109, 116, 123, 130, 137, 144, 151, 158, 165, 172, 179, 186, 193, 200, 207, 214, 221, 228, 235, 242, 249, 0, 7, 14, 21, 28, 35, 42, 49, 56, 63, 70, 77, 84, 91, 98, 105, 112, 119, 126, 133, 140, 147, 154, 161, 168, 175, 182, 189, 196, 203, 210, 217, 224, 231, 238, 245, 252, 3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108, 115, 122, 129, 136, 143, 150, 157, 164, 171, 178, 185, 192, 199, 206, 213, 220, 227, 234, 241, 248, 255, 6, 13, 20, 27, 34, 41, 48])),
        ("2a030a0178", FromModem::Data(vec![120])),
        ("2a00", FromModem::Data(Vec::new())),
        ("3200", FromModem::Progress { accepted: 0, delivered: 0 }),
        ("320608b00910b303", FromModem::Progress { accepted: 1200, delivered: 435 }),
        ("321208ffffffffffffffffff0110808080808020", FromModem::Progress { accepted: 18446744073709551615, delivered: 1099511627776 }),
        ("3a0a0a054b3742424228b602", FromModem::Disconnected { peer: "K7BBB".into(), reason: Reason::ClosedByHost, delivered: 0, lost: 0, received: 310 }),
        ("3a110a054b37424242100118b009200728b702", FromModem::Disconnected { peer: "K7BBB".into(), reason: Reason::ClosedByPeer, delivered: 1200, lost: 7, received: 311 }),
        ("3a0f0a054b37424242100218e01228b802", FromModem::Disconnected { peer: "K7BBB".into(), reason: Reason::TimedOut, delivered: 2400, lost: 0, received: 312 }),
        ("3a110a054b37424242100318901c200728b902", FromModem::Disconnected { peer: "K7BBB".into(), reason: Reason::NoAnswer, delivered: 3600, lost: 7, received: 313 }),
        ("3a0f0a054b37424242100418c02528ba02", FromModem::Disconnected { peer: "K7BBB".into(), reason: Reason::Aborted, delivered: 4800, lost: 0, received: 314 }),
        ("3a00", FromModem::Disconnected { peer: String::new(), reason: Reason::ClosedByHost, delivered: 0, lost: 0, received: 0 }),
        ("42020801", FromModem::Transmit { on: true }),
        ("4200", FromModem::Transmit { on: false }),
        ("4a0c0d0000d04010041d00007542", FromModem::Link { snr_db: 6.5, level: 4, send_rate: 61.25, receive_rate: 0.0 }),
        ("4a0a0d000070c02500800f43", FromModem::Link { snr_db: -3.75, level: 0, send_rate: 0.0, receive_rate: 143.5 }),
        ("4a02100a", FromModem::Link { snr_db: 0.0, level: 10, send_rate: 0.0, receive_rate: 0.0 }),
        ("4a050d00000080", FromModem::Link { snr_db: -0.0, level: 0, send_rate: 0.0, receive_rate: 0.0 }),
        ("52130a05573641414112054b374242421d00004441", FromModem::Heard { from: "W6AAA".into(), to: "K7BBB".into(), snr_db: 12.25 }),
        ("520c0a054b374242421d0000c0bf", FromModem::Heard { from: "K7BBB".into(), to: String::new(), snr_db: -1.5 }),
    ]
}

const NEWER_CONNECT: &str = "08092a110a054b3742424210027807820103616263f00101fd0100000000e9010000000000000000";
const NEWER_KIND: &str = "080ac202020801";
