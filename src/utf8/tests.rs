use super::{CLASS_STARTS, HIGH, INVALID, LOW, step, valid_groups};

#[test]
fn byte_class_tables_preserve_every_transition() {
    for byte in 0..=u8::MAX {
        let packed = if byte < 0xc0 {
            LOW[usize::from(byte >> 4)]
        } else {
            HIGH[usize::from(byte - 0xc0)]
        };
        assert_eq!(packed >> 4, packed & 15);
        let representative = CLASS_STARTS[usize::from(packed & 15)];
        for state in 0..INVALID {
            assert_eq!(step(state, byte), step(state, representative));
        }
    }
}

#[test]
fn four_byte_groups_match_standard_utf8_validation_in_every_entry_state() {
    let prefixes: &[&[u8]] = &[
        b"", b"\xc2", b"\xe1", b"\xf1", b"\xe0", b"\xed", b"\xf0", b"\xf4",
    ];
    let suffixes: &[&[u8]] = &[
        b"",
        b"\x80",
        b"\x80\x80",
        b"\xa0\x80",
        b"\x80\x80\x80",
        b"\x90\x80\x80",
    ];
    for prefix in prefixes {
        let mut bytes = [b'a'; 32];
        bytes[16 - prefix.len()..16].copy_from_slice(prefix);
        for mut key in 0..CLASS_STARTS.len().pow(4) {
            for byte in &mut bytes[16..20] {
                *byte = CLASS_STARTS[key % CLASS_STARTS.len()];
                key /= CLASS_STARTS.len();
            }
            for suffix in suffixes {
                bytes[20..23].fill(b'a');
                bytes[20..20 + suffix.len()].copy_from_slice(suffix);
                assert_eq!(
                    valid_groups(&bytes),
                    std::str::from_utf8(&bytes).is_ok(),
                    "{bytes:x?}"
                );
            }
        }
    }
}

#[test]
fn all_byte_values_match_standard_validation_at_vector_and_tail_boundaries() {
    let text = "aßࠀ日\u{d7ff}\u{e000}\u{10000}🦀\u{10ffff}".repeat(4);
    for offset in 0..16 {
        let mut bytes = vec![b' '; offset];
        bytes.extend_from_slice(text.as_bytes());
        for end in bytes.len() - 16..=bytes.len() {
            for i in end - 32..end {
                let original = bytes[i];
                for byte in 0..=255 {
                    bytes[i] = byte;
                    let input = &bytes[..end];
                    assert_eq!(
                        valid_groups(input),
                        std::str::from_utf8(input).is_ok(),
                        "offset {offset}, end {end}, byte {byte:x} at {i}"
                    );
                }
                bytes[i] = original;
            }
        }
    }
}

#[test]
fn large_batches_reject_truncated_input_with_or_without_ascii_runs() {
    for middle in ["文".repeat(1024), "a".repeat(3072)] {
        let end = "語".repeat(65536);
        let mut bytes = [end.as_str(), &middle, &end].concat().into_bytes();
        assert!(super::from_utf8(&bytes).is_ok());
        bytes.pop();
        assert!(super::from_utf8(&bytes).is_err());
    }
}
