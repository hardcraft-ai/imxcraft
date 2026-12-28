// SPDX-License-Identifier: Apache-2.0
//! The messages of the kernel's NFC interface (generic netlink, `linux/nfc.h`): made and read as plain bytes.

pub const CONTROL: u16 = 16;
pub const ERROR: u16 = 2;
pub const DONE: u16 = 3;
/// Commands of the NFC family, and of the control family that tells its number.
pub const DEV_UP: u8 = 2;
pub const START_POLL: u8 = 6;
pub const STOP_POLL: u8 = 7;
pub const GET_TARGET: u8 = 8;
pub const TARGETS_FOUND: u8 = 9;
pub const GET_FAMILY: u8 = 3;
/// Attributes.
pub const DEVICE: u16 = 1;
pub const PROTOCOLS: u16 = 3;
const NFCID1: u16 = 7;
const ISO15693_UID: u16 = 18;
pub const FAMILY_ID: u16 = 1;
pub const FAMILY_NAME: u16 = 2;
pub const GROUPS: u16 = 7;
pub const GROUP_ID: u16 = 2;
/// Request that is answered, and one that is answered with a list.
pub const ASK: u16 = 0x5;
pub const LIST: u16 = 0x305;

pub fn attribute(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut a = [&(data.len() as u16 + 4).to_le_bytes()[..], &kind.to_le_bytes(), data].concat();
    a.resize(a.len().next_multiple_of(4), 0);
    a
}
pub fn message(family: u16, flags: u16, number: u32, command: u8, attributes: &[u8]) -> Vec<u8> {
    [&(20 + attributes.len() as u32).to_le_bytes()[..], &family.to_le_bytes(), &flags.to_le_bytes(), &number.to_le_bytes(), &[0; 4], &[command, 1, 0, 0], attributes].concat()
}
fn u16_at(b: &[u8], i: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?)) }
pub fn u32_of(b: &[u8]) -> Option<u32> { Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)) }

/// One message: its type, its number and what is in it.
pub struct Message<'a> { pub kind: u16, pub number: u32, pub body: &'a [u8] }
/// All that came at once.
pub fn messages(mut b: &[u8]) -> Vec<Message<'_>> {
    let mut all = vec![];
    while let (Some(n), Some(kind), Some(number)) = (u32_of(b), u16_at(b, 4), b.get(8..).and_then(u32_of)) {
        let Some(body) = b.get(16..n as usize) else { break };
        all.push(Message { kind, number, body });
        b = b.get((n as usize).next_multiple_of(4)..).unwrap_or_default();
    }
    all
}
pub fn attributes(mut b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut all = vec![];
    while let (Some(n), Some(kind)) = (u16_at(b, 0), u16_at(b, 2)) {
        let Some(data) = b.get(4..n as usize) else { break };
        all.push((kind & 0x3fff, data));
        b = b.get((n as usize).next_multiple_of(4)..).unwrap_or_default();
    }
    all
}
pub fn find<'a>(all: &[(u16, &'a [u8])], kind: u16) -> Option<&'a [u8]> { all.iter().find(|a| a.0 == kind).map(|a| a.1) }
/// The tag's number in hexadecimal and what it speaks, from an answer to [`GET_TARGET`].
pub fn tag(body: &[u8]) -> Option<(String, u32)> {
    let a = attributes(body.get(4..)?);
    let speaks = u32_of(find(&a, PROTOCOLS)?)?;
    let number = [NFCID1, ISO15693_UID].iter().find_map(|k| find(&a, *k).filter(|n| !n.is_empty()))?;
    Some((number.iter().map(|b| format!("{b:02x}")).collect(), speaks))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn asks_as_the_kernel_reads() {
        let m = message(0x1c, ASK, 7, START_POLL, &[attribute(DEVICE, &0u32.to_le_bytes()), attribute(PROTOCOLS, &0xfeu32.to_le_bytes())].concat());
        assert_eq!(m, [36, 0, 0, 0, 0x1c, 0, 5, 0, 7, 0, 0, 0, 0, 0, 0, 0, 6, 1, 0, 0, 8, 0, 1, 0, 0, 0, 0, 0, 8, 0, 3, 0, 0xfe, 0, 0, 0]);
        assert_eq!(attribute(FAMILY_NAME, b"nfc\0").len(), 8);
        assert_eq!(attribute(9, &[1, 2, 3, 4, 5]), [9, 0, 9, 0, 1, 2, 3, 4, 5, 0, 0, 0]);
    }
    #[test] fn finds_the_number_of_a_tag() {
        let target = |k, n: &[u8]| message(0x1c, 2, 1, GET_TARGET, &[attribute(4, &[0; 4]), attribute(PROTOCOLS, &16u32.to_le_bytes()), attribute(k, n)].concat());
        let two = [target(7, &[4, 0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6]), target(18, &[0xe0, 4])].concat();
        let read: Vec<_> = messages(&two).iter().map(|m| (m.kind, m.number, tag(m.body))).collect();
        assert_eq!(read, [(0x1c, 1, Some(("04a1b2c3d4e5f6".into(), 16))), (0x1c, 1, Some(("e004".into(), 16)))]);
        assert_eq!(tag(messages(&target(7, &[]))[0].body), None);
    }
    #[test] fn what_is_cut_short_or_nonsense_is_left() {
        let m = message(0x1c, 2, 1, GET_TARGET, &attribute(PROTOCOLS, &[1, 0, 0, 0]));
        for n in 0..m.len() { assert!(messages(&m[..n]).is_empty()); }
        for b in [&[0u8; 40][..], &[0xff; 40], &[3, 0, 1, 0], &[]] { let _ = messages(b); assert!(attributes(b).len() < 11 && tag(b).is_none()); }
    }
}
