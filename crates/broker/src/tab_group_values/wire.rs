use super::{Decision, Frame, Item, V1_MAX_TABS};

pub const CAPTURE_BYTES: usize = 64 + 2 * V1_MAX_TABS * 12;
pub const DECISION_BYTES: usize = 16;

impl Frame {
    /// Stable little-endian wire values. No casts of unauthenticated memory.
    pub fn from_wire(bytes: &[u8; CAPTURE_BYTES]) -> Self {
        let word = |offset| read_word(bytes, offset);
        let wide = |offset| {
            u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("fixed capture"))
        };
        let items = |base: usize| {
            std::array::from_fn(|index| {
                let offset = base + index * 12;
                Item {
                    id: word(offset),
                    group: word(offset + 4),
                    flags: word(offset + 8),
                }
            })
        };
        Self {
            version: word(0),
            event: word(4),
            lifetime: wide(8),
            revision: wide(16),
            at_ms: wide(24),
            flags: word(32),
            count: word(36),
            group_count: word(40),
            active: word(44),
            subject: word(48),
            target: word(52),
            hit: word(56),
            remembered: word(60),
            tabs: items(64),
            groups: items(64 + V1_MAX_TABS * 12),
        }
    }

    pub fn to_wire(&self) -> [u8; CAPTURE_BYTES] {
        let mut bytes = [0; CAPTURE_BYTES];
        put_words(&mut bytes[..8], [self.version, self.event]);
        for (index, value) in [self.lifetime, self.revision, self.at_ms]
            .into_iter()
            .enumerate()
        {
            let offset = 8 + index * 8;
            bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        put_words(
            &mut bytes[32..64],
            [
                self.flags,
                self.count,
                self.group_count,
                self.active,
                self.subject,
                self.target,
                self.hit,
                self.remembered,
            ],
        );
        for (slot, item) in bytes[64..]
            .as_chunks_mut::<12>()
            .0
            .iter_mut()
            .zip(self.tabs.iter().chain(&self.groups))
        {
            put_words(slot, [item.id, item.group, item.flags]);
        }
        bytes
    }
}

impl Decision {
    pub fn from_wire(bytes: &[u8; DECISION_BYTES]) -> Self {
        Self::effect(
            read_word(bytes, 0),
            read_word(bytes, 4),
            read_word(bytes, 8),
            read_word(bytes, 12),
        )
    }

    pub fn to_wire(self) -> [u8; DECISION_BYTES] {
        let mut bytes = [0; DECISION_BYTES];
        put_words(
            &mut bytes,
            [self.kind, self.subject, self.target, self.flags],
        );
        bytes
    }
}

fn read_word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("fixed word"))
}

fn put_words(bytes: &mut [u8], words: impl IntoIterator<Item = u32>) {
    for (slot, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *slot = word.to_le_bytes();
    }
}
