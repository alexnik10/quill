# Changes made by the Quill project

This directory is zbus 5.19.0 from crates.io (MIT), the D-Bus library that
ksni, accesskit_unix, atspi, ashpd 0.13 and Quill itself use on Linux, used
through `[patch.crates-io]` in Quill's `Cargo.toml`. Commit `13a21338a` added the
unmodified registry copy (without `.cargo_vcs_info.json` and
`Cargo.toml.orig`), so `git diff 13a21338a -- third_party/zbus` shows every
change. Changed code is marked `QUILL`. The package's sha256 is
`5db4be7c075cb421e4b7ee645541604239bd243ba7c357511f4ff3a74b555907`.

It goes away when all of these are on zbus 6, or when a fixed 5.x exists.

## Changes

RUSTSEC-2026-0724: the D-Bus specification asks that header fields and flags
which a program does not know are ignored. 5.19.0 refuses the message, and the
reader stops at the first message it cannot read, so one such message from any
peer cut the program off from the bus. The two places:

- `src/message/field_code.rs`: `FieldCode` has the codes 1 to 9 and reads any
  other as an error. It now has `Unknown` for the others and `Invalid` for 0,
  which the specification rules out and which stays an error.
- `src/message/header.rs`: the flags of `PrimaryHeader` are read by
  `BitFlags`, which refuses unknown bits. They are now dropped.

A connection reads a header in two steps (`Message::from_raw_parts` and, for
file descriptors received early, `src/connection/socket/mod.rs`):

- `src/message/skip.rs` (new) walks the bytes of the list of fields and finds
  where each one ends. Those with an unknown code go no further.
- `Fields::read` in `src/message/fields.rs` reads each known field through
  zvariant as before (`Fields::set` is the match that was in `FieldsVisitor`).

The walk does not go through zvariant, which counts the containers of the whole
header against the limits of one signature. The list and the field use up one
array and one structure of its 32 each, so a value with 32 of either, which a
signature may have and a bus passes on, still closed the connection. The walk
only has the limit of 64 containers in all.

It checks what zvariant checks: padding, lengths, UTF-8, booleans and
signatures, so an unknown field that is cut short or malformed is still an
error. As with zvariant, the text of a `g` or an `o` value in an unknown field
is not checked beyond UTF-8, nor the 0 after a string; a bus refuses those
itself. The index of a file descriptor is not looked up: a wrong index in a
field nobody knows would else close the connection. zbus 6.9.0 does not look
it up either.

A signature with GVariant's "maybe" type is refused before the walk, as zbus
6.9.0 does. zvariant only reads one when its `gvariant` feature is on, which
nothing in Quill turns on.

`Header` can also be decoded on its own through serde. That way unknown fields
are ignored too, within zvariant's limits; no connection uses it.

What zbus writes did not change. The idea is upstream's
(https://github.com/z-galaxy/zbus/pull/2251, in zbus 6.9.0, MIT); the code is
not, as zbus 6 has another parser.

An invalid path or name in a known field still panics in `FieldPos::read`, as in
the unmodified 5.19.0. A bus refuses such a message first, so this matters only
if Quill ever uses zbus 5 without a bus.

A message of an unknown type is still an error, as it is in zbus 6.9.0.

Tests: `src/dbus_header_tests.rs` in Quill, over a socket pair and without a
bus, in both byte orders. Those for unknown fields and flags fail with the
unmodified crate.
