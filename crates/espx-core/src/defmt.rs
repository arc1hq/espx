use crate::event::{Event, Level};
use crate::paths;
use defmt_decoder::{Encoding, Locations, Table};
use std::path::Path;

const FRAME_START: &[u8] = &[0xFF, 0x00];
const FRAME_END: &[u8] = &[0x00];
const LONGEST_FRAME: usize = 4096;

pub enum Piece<'a> {
    Raw(&'a [u8]),
    Frame(&'a [u8]),
}

#[derive(Default)]
pub struct Delimiter {
    buffer: Vec<u8>,
    in_frame: bool,
}

impl Delimiter {
    fn search(haystack: &[u8], look_for_end: bool) -> Option<(usize, usize)> {
        let needle = if look_for_end { FRAME_END } else { FRAME_START };
        let start = if look_for_end {
            haystack.iter().position(|&b| b != 0)?
        } else {
            0
        };
        let end = haystack[start..]
            .windows(needle.len())
            .position(|window| window == needle)?;
        Some((start, start + end))
    }

    pub fn feed(&mut self, bytes: &[u8], mut on: impl FnMut(Piece<'_>)) {
        self.buffer.extend_from_slice(bytes);
        while let Some((start, end)) = Self::search(&self.buffer, self.in_frame) {
            let needle = if self.in_frame {
                FRAME_END
            } else {
                FRAME_START
            };
            let piece = &self.buffer[start..end];
            if self.in_frame {
                on(Piece::Frame(piece));
            } else if !piece.is_empty() {
                on(Piece::Raw(piece));
            }
            self.in_frame = !self.in_frame;
            self.buffer.drain(..end + needle.len());
        }
        if self.in_frame && self.buffer.len() > LONGEST_FRAME {
            on(Piece::Raw(&self.buffer));
            self.buffer.clear();
            self.in_frame = false;
        }
        if !self.in_frame {
            let keep = usize::from(self.buffer.ends_with(&[0xFF]));
            let ready = self.buffer.len() - keep;
            if ready > 0 {
                on(Piece::Raw(&self.buffer[..ready]));
                self.buffer.drain(..ready);
            }
        }
    }

    pub fn flush(&mut self, mut on: impl FnMut(Piece<'_>)) {
        if !self.buffer.is_empty() {
            on(Piece::Raw(&self.buffer));
            self.buffer.clear();
        }
        self.in_frame = false;
    }
}

pub struct Frames {
    table: Table,
    locations: Locations,
}

impl Frames {
    pub fn load(elf: &Path) -> Result<Frames, String> {
        let bytes =
            std::fs::read(elf).map_err(|e| format!("could not read {}: {e}", elf.display()))?;
        let table = match Table::parse(&bytes) {
            Ok(Some(table)) => table,
            Ok(None) => return Err(format!("{} has no defmt data", elf.display())),
            Err(e) => {
                return Err(format!(
                    "could not read the defmt data in {}: {e}",
                    elf.display()
                ))
            }
        };
        if table.encoding() != Encoding::Rzcobs {
            return Err(format!(
                "{} uses the {:?} defmt encoding; only rzcobs frames can share a port with text",
                elf.display(),
                table.encoding()
            ));
        }
        let locations = table.get_locations(&bytes).unwrap_or_default();
        Ok(Frames { table, locations })
    }

    pub fn decode(&self, frame: &[u8], root: Option<&Path>) -> Option<Event> {
        let mut decoder = self.table.new_stream_decoder();
        decoder.received(frame);
        decoder.received(FRAME_END);
        let frame = decoder.decode().ok()?;
        let location = self.locations.get(&frame.index());
        Some(Event::Line {
            text: frame.display_message().to_string(),
            level: frame.level().and_then(|level| Level::parse(level.as_str())),
            module: location.map(|l| l.module.clone()),
            location: location.map(|l| {
                let file = root
                    .and_then(|root| paths::within(&l.file, root))
                    .unwrap_or_else(|| paths::spelled(&l.file));
                format!("{file}:{}", l.line)
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(chunks: &[&[u8]]) -> Vec<(bool, Vec<u8>)> {
        let mut delimiter = Delimiter::default();
        let mut seen = Vec::new();
        for chunk in chunks {
            delimiter.feed(chunk, |piece| match piece {
                Piece::Raw(bytes) => seen.push((false, bytes.to_vec())),
                Piece::Frame(bytes) => seen.push((true, bytes.to_vec())),
            });
        }
        seen
    }

    #[test]
    fn frames_are_cut_out_of_the_text_stream() {
        let seen = pieces(&[b"boot\n\xff\x00\x01\x02\x03\x00more\n"]);
        assert_eq!(
            seen,
            [
                (false, b"boot\n".to_vec()),
                (true, b"\x01\x02\x03".to_vec()),
                (false, b"more\n".to_vec()),
            ]
        );
    }

    #[test]
    fn a_frame_split_across_reads_is_reassembled() {
        let seen = pieces(&[b"a\xff", b"\x00\x01\x02", b"\x03\x00b"]);
        assert_eq!(
            seen,
            [
                (false, b"a".to_vec()),
                (true, b"\x01\x02\x03".to_vec()),
                (false, b"b".to_vec()),
            ]
        );
    }

    #[test]
    fn leading_zeros_and_runaway_frames_do_not_stall() {
        let seen = pieces(&[b"\xff\x00\x00\x00\x07\x00"]);
        assert_eq!(seen, [(true, b"\x07".to_vec())]);
        let long = vec![1u8; LONGEST_FRAME + 10];
        let mut input = b"\xff\x00".to_vec();
        input.extend(&long);
        let seen = pieces(&[&input]);
        assert_eq!(seen.len(), 1);
        assert!(!seen[0].0);
        assert_eq!(seen[0].1.len(), LONGEST_FRAME + 10);
    }

    #[test]
    fn a_missing_or_plain_elf_is_a_message_not_a_panic() {
        assert!(Frames::load(Path::new("/nonexistent/elf")).is_err());
        let dir = std::env::temp_dir().join(format!("espx-defmt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("plain");
        std::fs::write(&plain, b"not an elf").unwrap();
        let error = Frames::load(&plain).err().unwrap();
        assert!(error.contains("plain"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
