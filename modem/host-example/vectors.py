#!/usr/bin/env python3
"""Writes modem/modem/src/host_vectors.rs: every host-interface message as the
standard Protocol Buffers library encodes it, for the modem's own encoder and
decoder to be tested against.

    pip install grpcio-tools
    python3 vectors.py > ../modem/src/host_vectors.rs
"""
import os, sys, tempfile
from grpc_tools import protoc

here = os.path.dirname(os.path.abspath(__file__))
docs = os.path.join(here, "..", "..", "docs")
out = tempfile.mkdtemp()
assert protoc.main(["protoc", f"-I{docs}", f"--python_out={out}", "host.proto"]) == 0
sys.path.insert(0, out)
import host_pb2 as pb  # noqa: E402


def s(text):
    return '"%s".into()' % text


def b(data):
    return "vec![%s]" % ", ".join(str(x) for x in data)


def f(x):
    return repr(float(x)) if x == x else "f32::NAN"


BIG = 2**64 - 1
to = []  # (message, Rust)


def T(id, rust, **kw):
    to.append((pb.ToModem(id=id, **kw), "ToModem { id: %d, cmd: %s }" % (id, rust)))


T(1, "Cmd::Hello { version: 1, client: %s }" % s("example 1.0"), hello=pb.Hello(version=1, client="example 1.0"))
T(2, "Cmd::Hello { version: 0, client: String::new() }", hello=pb.Hello())
T(3, "Cmd::Hello { version: 4294967295, client: %s }" % s("Grüße"), hello=pb.Hello(version=2**32 - 1, client="Grüße"))
T(4, "Cmd::Configure { my_call: %s, key_lead_ms: 0, link_timeout_s: 0 }" % s("W6AAA"), configure=pb.Configure(my_call="W6AAA"))
T(5, "Cmd::Configure { my_call: String::new(), key_lead_ms: 50, link_timeout_s: 0 }", configure=pb.Configure(key_lead_ms=50))
T(6, "Cmd::Configure { my_call: %s, key_lead_ms: 300, link_timeout_s: 120 }" % s("VE3-ABC/P"),
  configure=pb.Configure(my_call="VE3-ABC/P", key_lead_ms=300, link_timeout_s=120))
T(7, "Cmd::Configure { my_call: String::new(), key_lead_ms: 0, link_timeout_s: 0 }", configure=pb.Configure())
T(8, "Cmd::Listen { enabled: true }", listen=pb.Listen(enabled=True))
T(9, "Cmd::Listen { enabled: false }", listen=pb.Listen())
T(7, "Cmd::Connect { to: %s, tries: 5 }" % s("K7BBB"), connect=pb.Connect(to="K7BBB", tries=5))
T(10, "Cmd::Connect { to: %s, tries: 0 }" % s("K7BBB"), connect=pb.Connect(to="K7BBB"))
T(11, "Cmd::Connect { to: String::new(), tries: 300 }", connect=pb.Connect(tries=300))
T(12, "Cmd::Data(%s)" % b(b"hello"), data=pb.Data(payload=b"hello"))
T(13, "Cmd::Data(Vec::new())", data=pb.Data())
blob = bytes((i * 7 + 3) % 256 for i in range(300))
T(14, "Cmd::Data(%s)" % b(blob), data=pb.Data(payload=blob))
T(15, "Cmd::Data(%s)" % b(bytes([0, 255, 128, 10, 0])), data=pb.Data(payload=bytes([0, 255, 128, 10, 0])))
T(16, "Cmd::Disconnect", disconnect=pb.Disconnect())
T(17, "Cmd::Abort", abort=pb.Abort())
T(18, "Cmd::Identify", identify=pb.Identify())
T(0, "Cmd::Identify", identify=pb.Identify())
T(2**32 - 1, "Cmd::Abort", abort=pb.Abort())
T(128, "Cmd::Disconnect", disconnect=pb.Disconnect())
T(19, "Cmd::Unknown")
T(0, "Cmd::Unknown")

frm = []


def F(rust, **kw):
    frm.append((pb.FromModem(**kw), "FromModem::" + rust))


E = ["Ok", "WrongState", "BadArgument", "QueueFull", "Unsupported"]
S = ["Idle", "Calling", "Connected", "Closing"]
R = ["ClosedByHost", "ClosedByPeer", "TimedOut", "NoAnswer", "Aborted"]

F("Welcome { version: 1, modem: %s, max_payload: 2048, queue_limit: 16384 }" % s("ratchet-modem 0.5.0"),
  welcome=pb.Welcome(version=1, modem="ratchet-modem 0.5.0", max_payload=2048, queue_limit=16384))
F("Welcome { version: 0, modem: String::new(), max_payload: 0, queue_limit: 0 }", welcome=pb.Welcome())
for i, e in enumerate(E):
    F("Result { id: %d, error: Error::%s, detail: String::new() }" % (i + 1, e), result=pb.Result(id=i + 1, error=i))
F("Result { id: 77, error: Error::WrongState, detail: %s }" % s("no session is open"),
  result=pb.Result(id=77, error=1, detail="no session is open"))
F("Result { id: 0, error: Error::Ok, detail: String::new() }", result=pb.Result())
for i, st in enumerate(S):
    F("Status { state: State::%s, peer: %s, listening: %s }" % (st, s("K7BBB") if i else "String::new()", "true" if i % 2 else "false"),
      status=pb.Status(state=i, peer="K7BBB" if i else "", listening=bool(i % 2)))
F("Status { state: State::Idle, peer: String::new(), listening: true }", status=pb.Status(listening=True))
F("Connected { peer: %s, incoming: false }" % s("K7BBB"), connected=pb.Connected(peer="K7BBB"))
F("Connected { peer: %s, incoming: true }" % s("W6AAA"), connected=pb.Connected(peer="W6AAA", incoming=True))
F("Data(%s)" % b(blob), data=pb.Data(payload=blob))
F("Data(%s)" % b(b"x"), data=pb.Data(payload=b"x"))
F("Data(Vec::new())", data=pb.Data())
F("Progress { accepted: 0, delivered: 0 }", progress=pb.Progress())
F("Progress { accepted: 1200, delivered: 435 }", progress=pb.Progress(accepted=1200, delivered=435))
F("Progress { accepted: %d, delivered: %d }" % (BIG, 2**40), progress=pb.Progress(accepted=BIG, delivered=2**40))
for i, r in enumerate(R):
    F("Disconnected { peer: %s, reason: Reason::%s, delivered: %d, lost: %d, received: %d }" % (s("K7BBB"), r, 1200 * i, 7 * (i % 2), 310 + i),
      disconnected=pb.Disconnected(peer="K7BBB", reason=i, delivered=1200 * i, lost=7 * (i % 2), received=310 + i))
F("Disconnected { peer: String::new(), reason: Reason::ClosedByHost, delivered: 0, lost: 0, received: 0 }", disconnected=pb.Disconnected())
F("Transmit { on: true }", transmit=pb.Transmit(on=True))
F("Transmit { on: false }", transmit=pb.Transmit())
F("Link { snr_db: 6.5, level: 4, send_rate: 61.25, receive_rate: 0.0 }", link=pb.Link(snr_db=6.5, level=4, send_rate=61.25))
F("Link { snr_db: -3.75, level: 0, send_rate: 0.0, receive_rate: 143.5 }", link=pb.Link(snr_db=-3.75, receive_rate=143.5))
F("Link { snr_db: 0.0, level: 10, send_rate: 0.0, receive_rate: 0.0 }", link=pb.Link(level=10))
F("Link { snr_db: -0.0, level: 0, send_rate: 0.0, receive_rate: 0.0 }", link=pb.Link(snr_db=-0.0))
F("Heard { from: %s, to: %s, snr_db: 12.25 }" % (s("W6AAA"), s("K7BBB")), heard=pb.Heard(to="K7BBB", snr_db=12.25, **{"from": "W6AAA"}))
F("Heard { from: %s, to: String::new(), snr_db: -1.5 }" % s("K7BBB"), heard=pb.Heard(snr_db=-1.5, **{"from": "K7BBB"}))

# What a later version of the interface might send to this one.
def tag(field, wire):
    return bytes([field << 3 | wire]) if field < 16 else bytes([(field << 3 | wire) & 0x7F | 0x80, field >> 4])

inner = pb.Connect(to="K7BBB", tries=2).SerializeToString() + tag(15, 0) + b"\x07" + tag(16, 2) + b"\x03abc"
newer_connect = b"\x08\x09" + tag(5, 2) + bytes([len(inner)]) + inner + tag(30, 0) + b"\x01" + tag(31, 5) + b"\0\0\0\0" + tag(29, 1) + b"\0" * 8
check = pb.ToModem.FromString(newer_connect)
assert check.id == 9 and check.connect.to == "K7BBB" and check.connect.tries == 2
newer_kind = b"\x08\x0a" + tag(40, 2) + b"\x02\x08\x01"
assert pb.ToModem.FromString(newer_kind).WhichOneof("msg") is None

print("// Written by host-example/vectors.py with the standard Protocol Buffers")
print("// library for Python. Do not edit: run the script again.")
print()
print("fn to_modem_vectors() -> Vec<(&'static str, ToModem)> {\n    vec![")
for m, rust in to:
    print('        ("%s", %s),' % (m.SerializeToString().hex(), rust))
print("    ]\n}\n")
print("fn from_modem_vectors() -> Vec<(&'static str, FromModem)> {\n    vec![")
for m, rust in frm:
    print('        ("%s", %s),' % (m.SerializeToString().hex(), rust))
print("    ]\n}\n")
print('const NEWER_CONNECT: &str = "%s";' % newer_connect.hex())
print('const NEWER_KIND: &str = "%s";' % newer_kind.hex())
