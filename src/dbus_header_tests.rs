//! Header fields and flags zbus does not know (RUSTSEC-2026-0724, the patch in
//! third_party/zbus): a peer at the other end of a socket pair, without a bus,
//! sends messages byte for byte and reads the answers. They are Quill's own
//! tests, so they also fail when the patched copy is no longer the one in use.

use async_io::Async;
use futures_lite::{StreamExt, future::block_on};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use zbus::message::{Flags, Message};
use zbus::{Connection, MessageStream, connection::Builder};

const CALL: u8 = 1;
const RETURN: u8 = 2;
const SERIAL: u32 = 77;
const UNKNOWN: u8 = 10;

/// How a message writes its numbers, which its first byte tells.
type Order = fn(u32) -> [u8; 4];
const LITTLE: Order = u32::to_le_bytes;
const BIG: Order = u32::to_be_bytes;

/// A field with a string, an object path or anything else as long as a string.
fn text(order: Order, code: u8, kind: u8, value: &str) -> Vec<u8> {
    let mut field = vec![code, 1, kind, 0];
    field.extend(order(value.len() as u32));
    field.extend(value.as_bytes());
    field.push(0);
    field
}

fn number(order: Order, code: u8, kind: u8, value: u32) -> Vec<u8> {
    let mut field = vec![code, 1, kind, 0];
    field.extend(order(value));
    field
}

/// A message of these fields, without a body.
fn message(order: Order, kind: u8, flags: u8, fields: &[Vec<u8>]) -> Vec<u8> {
    let mut array = Vec::new();
    for field in fields {
        array.resize(array.len().next_multiple_of(8), 0);
        array.extend(field);
    }
    let first = if order(1)[0] == 1 { b'l' } else { b'B' };
    let mut bytes = vec![first, kind, flags, 1];
    bytes.extend(order(0));
    bytes.extend(order(SERIAL));
    bytes.extend(order(array.len() as u32));
    bytes.extend(array);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes
}

/// A call every connection answers, with `more` before its last field.
fn ping(order: Order, flags: u8, more: &[Vec<u8>]) -> Vec<u8> {
    let mut fields = vec![
        text(order, 1, b'o', "/"),
        text(order, 2, b's', "org.freedesktop.DBus.Peer"),
    ];
    fields.extend_from_slice(more);
    fields.push(text(order, 3, b's', "Ping"));
    message(order, CALL, flags, &fields)
}

/// The next message the peer gets, whole.
fn receive(peer: &mut UnixStream) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    peer.read_exact(&mut bytes).expect("a message");
    let at = |bytes: &[u8], at: usize| {
        let number: [u8; 4] = bytes[at..at + 4].try_into().expect("four bytes");
        match bytes[0] {
            b'l' => u32::from_le_bytes(number) as usize,
            _ => u32::from_be_bytes(number) as usize,
        }
    };
    let whole = (16 + at(&bytes, 12)).next_multiple_of(8) + at(&bytes, 4);
    bytes.resize(whole, 0);
    peer.read_exact(&mut bytes[16..]).expect("the rest of it");
    bytes
}

/// A connection with its messages, and the peer at the other end.
fn connect() -> (Connection, MessageStream, UnixStream) {
    let (ours, peer) = UnixStream::pair().expect("a socket pair");
    let socket = Async::new(ours).expect("a socket");
    let guid = "0123456789abcdef0123456789abcdef";
    // With something to serve, it is built once it takes calls.
    let builder = Builder::authenticated_socket(socket, guid).expect("a builder");
    let builder = builder.serve_at("/", zbus::fdo::ObjectManager);
    let connection = block_on(builder.expect("served").build()).expect("a connection");
    let stream = MessageStream::from(&connection);
    (connection, stream, peer)
}

/// What the connection reads when the peer sends `bytes`.
fn read(bytes: &[u8]) -> zbus::Result<Message> {
    let (_connection, mut stream, mut peer) = connect();
    peer.write_all(bytes).expect("sent");
    block_on(stream.next()).expect("a message or an error")
}

/// An unknown field with a byte in `depth` structures in each other.
fn structures(depth: usize) -> Vec<u8> {
    let signature = [vec![b'('; depth], vec![b'y'], vec![b')'; depth]].concat();
    let mut field = vec![UNKNOWN, signature.len() as u8];
    field.extend(signature);
    field.push(0);
    field.resize(field.len().next_multiple_of(8), 0);
    field.push(7);
    field
}

/// An unknown field with a byte in `depth` arrays in each other.
fn arrays(order: Order, depth: usize) -> Vec<u8> {
    let mut field = vec![UNKNOWN, depth as u8 + 1];
    field.extend(vec![b'a'; depth]);
    field.extend([b'y', 0]);
    field.resize(field.len().next_multiple_of(4), 0);
    for inside in (0..depth as u32).rev() {
        field.extend(order(inside * 4 + 1));
    }
    field.push(7);
    field
}

/// The message in `bytes`, without a connection.
fn parse(bytes: Vec<u8>) -> zbus::Result<Message> {
    let context = zbus::zvariant::serialized::Context::new_dbus(zbus::zvariant::LE, 0);
    // SAFETY: nothing but the header is read, and any bytes may stand there.
    unsafe { Message::from_bytes(zbus::zvariant::serialized::Data::new(bytes, context)) }
}

/// Fields of an unknown code with values of every shape.
fn unknown_fields() -> Vec<Vec<u8>> {
    vec![
        text(LITTLE, UNKNOWN, b's', "new"),
        text(LITTLE, 255, b'o', "/new"),
        number(LITTLE, UNKNOWN, b'u', 7),
        // A file descriptor that did not come with the message, alone, in a
        // variant, in a structure, in an array and in a dictionary.
        number(LITTLE, UNKNOWN, b'h', 7),
        vec![UNKNOWN, 1, b'v', 0, 1, b'h', 0, 0, 7, 0, 0, 0],
        vec![UNKNOWN, 4, b'(', b'h', b'y', b')', 0, 0, 7, 0, 0, 0, 1],
        vec![
            UNKNOWN, 2, b'a', b'h', 0, 0, 0, 0, 8, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0,
        ],
        [
            &[UNKNOWN, 5, b'a', b'{', b'y', b'h', b'}', 0][..],
            &[8, 0, 0, 0, 0, 0, 0, 0],
            &[1, 0, 0, 0, 7, 0, 0, 0],
        ]
        .concat(),
    ]
}

#[test]
fn a_field_of_an_unknown_code_is_ignored() {
    let all = unknown_fields();
    for more in all.iter().map(std::slice::from_ref).chain([&all[..]]) {
        let message = read(&ping(LITTLE, 0, more)).unwrap_or_else(|e| panic!("{more:?}: {e}"));
        let header = message.header();
        assert_eq!(header.path().map(|path| path.as_str()), Some("/"));
        let interface = header.interface().map(|name| name.as_str());
        assert_eq!(interface, Some("org.freedesktop.DBus.Peer"));
        assert_eq!(header.member().map(|name| name.as_str()), Some("Ping"));
        assert_eq!(header.primary().serial_num().get(), SERIAL);
        assert!(header.destination().is_none() && header.unix_fds().is_none());
    }
}

/// `depth` variants in each other as the value of an unknown field, with a
/// byte in the last.
fn variants(depth: usize) -> Vec<u8> {
    let mut field = vec![UNKNOWN];
    field.extend([1, b'v', 0].repeat(depth - 1));
    field.extend([1, b'y', 0, 7]);
    field
}

/// The call with this field is read, its known fields are right, and the
/// connection answers it.
fn assert_ignored(order: Order, field: Vec<u8>) {
    let bytes = ping(order, 0, std::slice::from_ref(&field));
    let (_connection, mut stream, mut peer) = connect();
    peer.write_all(&bytes).expect("sent");
    let read = block_on(stream.next()).expect("a message or an error");
    let message = read.unwrap_or_else(|e| panic!("{field:?}: {e}"));
    let header = message.header();
    assert_eq!(header.path().map(|path| path.as_str()), Some("/"));
    let interface = header.interface().map(|name| name.as_str());
    assert_eq!(interface, Some("org.freedesktop.DBus.Peer"));
    assert_eq!(header.member().map(|name| name.as_str()), Some("Ping"));
    assert_eq!(header.primary().serial_num().get(), SERIAL);
    assert_eq!(receive(&mut peer)[1], RETURN);
}

/// A signature may hold 32 structures in each other, whatever the header
/// around it already counts.
#[test]
fn an_unknown_field_of_32_structures_is_ignored() {
    assert_ignored(LITTLE, structures(32));
    assert_ignored(BIG, structures(32));
}

#[test]
fn an_unknown_field_of_32_arrays_is_ignored() {
    assert_ignored(LITTLE, arrays(LITTLE, 32));
    assert_ignored(BIG, arrays(BIG, 32));
}

/// 64 containers around a value, with the list of fields and the field.
#[test]
fn a_value_in_more_than_64_containers_is_an_error() {
    for order in [LITTLE, BIG] {
        assert_ignored(order, variants(62));
        assert!(read(&ping(order, 0, &[variants(63)])).is_err());
        assert!(read(&ping(order, 0, &[variants(200)])).is_err());
    }
}

/// Every message whose fields end early or have one byte changed is read or
/// refused, and a refused one is an error, not the end of the program.
#[test]
fn no_bytes_are_more_than_an_error() {
    let mut fields = unknown_fields();
    fields.extend([structures(32), arrays(LITTLE, 32), variants(62)]);
    for field in fields {
        let message = message(LITTLE, CALL, 0, &[text(LITTLE, 3, b's', "Ping"), field]);
        let end = 16 + u32::from_le_bytes(message[12..16].try_into().expect("a length")) as usize;
        for at in 16..end {
            for byte in [0, 1, 0x7f, 0xff, b'a', b'(', b'v', b'h'] {
                let mut bytes = message.clone();
                bytes[at] = byte;
                let _ = parse(bytes);
            }
            // The fields end here instead.
            let mut bytes = message.clone();
            bytes[12..16].copy_from_slice(&(at as u32 - 16).to_le_bytes());
            let _ = parse(bytes);
        }
    }
}

#[test]
fn an_unknown_flag_is_ignored_and_the_known_ones_stay() {
    let message = read(&ping(LITTLE, 0x80 | 0x08 | Flags::NoAutoStart as u8, &[])).expect("read");
    assert_eq!(message.primary_header().flags(), Flags::NoAutoStart);
    assert_eq!(
        message.header().member().map(|name| name.as_str()),
        Some("Ping")
    );
}

#[test]
fn the_connection_still_answers_after_such_messages() {
    let (_connection, mut stream, mut peer) = connect();
    for bytes in [
        ping(LITTLE, 0, &unknown_fields()),
        ping(LITTLE, 0xf8, &[]),
        ping(LITTLE, 0xf8, &unknown_fields()),
        ping(LITTLE, 0, &[]),
    ] {
        peer.write_all(&bytes).expect("sent");
        let read = block_on(stream.next()).expect("a message or an error");
        assert!(read.is_ok(), "{read:?}");
        let answer = receive(&mut peer);
        assert_eq!(answer[1], RETURN);
        assert_eq!(answer[16..24], number(LITTLE, 5, b'u', SERIAL));
    }
}

#[test]
fn a_malformed_field_is_still_an_error() {
    for field in [
        // The code that is never valid.
        text(LITTLE, 0, b's', "zero"),
        // A known field of another type, and a name that is none.
        number(LITTLE, 6, b'u', 7),
        text(LITTLE, 6, b's', "not a name"),
        // Unknown ones: a string and an array past the end of the fields.
        vec![UNKNOWN, 1, b's', 0, 0xff, 0, 0, 0, b'a', 0],
        vec![UNKNOWN, 2, b'a', b'y', 0, 0, 0, 0, 0xff, 0, 0, 0, 1],
        // No type, half a type, a string that is not UTF-8, a boolean of 2.
        vec![UNKNOWN, 0, 0],
        vec![UNKNOWN, 1, b'(', 0, 0, 0, 0, 0],
        // GVariant's "maybe", which zvariant only reads with its `gvariant`.
        vec![UNKNOWN, 2, b'm', b'y', 0, 0, 0, 0, 1],
        vec![UNKNOWN, 3, b'a', b'm', b'y', 0, 0, 0, 0, 0, 0, 0],
        vec![UNKNOWN, 1, b's', 0, 1, 0, 0, 0, 0xff, 0],
        number(LITTLE, UNKNOWN, b'b', 2),
    ] {
        // The last one, so that nothing after it can be taken for its end.
        let bytes = message(
            LITTLE,
            CALL,
            0,
            &[
                text(LITTLE, 1, b'o', "/"),
                text(LITTLE, 3, b's', "Ping"),
                field,
            ],
        );
        assert!(read(&bytes).is_err(), "{bytes:?}");
    }
}
