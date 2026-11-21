use std::collections::BTreeMap;

pub fn parse_words(text: &str) -> BTreeMap<u64, u32> {
    let mut words = BTreeMap::new();
    for line in text.lines() {
        let Some((address, values)) = line.trim().split_once(':') else {
            continue;
        };
        let Ok(mut address) = u64::from_str_radix(address.trim(), 16) else {
            continue;
        };
        for value in values.split_whitespace() {
            let Ok(word) = u32::from_str_radix(value, 16) else {
                break;
            };
            words.insert(address, word);
            address += 4;
        }
    }
    words
}

pub fn parse_bytes(text: &str) -> Vec<(u64, u8)> {
    let mut bytes = Vec::new();
    for line in text.lines() {
        let Some((address, values)) = line.trim().split_once(':') else {
            continue;
        };
        let Ok(mut address) = u64::from_str_radix(address.trim(), 16) else {
            continue;
        };
        for value in values.split_whitespace() {
            let Ok(byte) = u8::from_str_radix(value, 16) else {
                break;
            };
            bytes.push((address, byte));
            address += 1;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_read_is_one_word_per_address() {
        let words = parse_words(include_str!("../../../tests/fixtures/probe-read-c6.txt"));
        assert_eq!(
            words.into_iter().collect::<Vec<_>>(),
            [(0x4080_0fc0, 0x304)]
        );
        let gpio = parse_words(include_str!("../../../tests/fixtures/probe-gpio-c6.txt"));
        assert_eq!(gpio.len(), 372);
        assert_eq!(gpio.get(&0x6009_1020), Some(&0x8000));
        assert_eq!(gpio.get(&0x6009_103c), Some(&0x5703_23f0));
        assert!(parse_words("Error: No connected probes were found.").is_empty());
    }

    #[test]
    fn a_byte_read_keeps_its_order() {
        let bytes = parse_bytes(include_str!("../../../tests/fixtures/probe-read-b8-c6.txt"));
        assert_eq!(bytes.len(), 64);
        assert_eq!(bytes[0], (0x4080_1158, 0));
        assert_eq!(bytes[22], (0x4080_116e, 0xd6));
        assert_eq!(bytes[63], (0x4080_1197, 0xff));
    }
}
