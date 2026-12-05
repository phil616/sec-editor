use std::{
    fs::{File, OpenOptions},
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

use ropey::{Rope, RopeBuilder};
use winc_core::{History, LineEnding, Selection, Transaction};

#[derive(Clone, Copy, Default)]
enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    fn read(input: impl Read) -> io::Result<(Self, Rope)> {
        const BLOCK: usize = 64 * 1024;
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "文件不是有效的 UTF-8 或带 BOM 的 UTF-16 文本",
            )
        };
        let mut input = BufReader::with_capacity(BLOCK, input);
        let mut prefix = Vec::with_capacity(3);
        input.by_ref().take(3).read_to_end(&mut prefix)?;
        let (encoding, skip) = match prefix.as_slice() {
            [0xff, 0xfe, ..] => (Self::Utf16Le, 2),
            [0xfe, 0xff, ..] => (Self::Utf16Be, 2),
            [0xef, 0xbb, 0xbf] => (Self::Utf8Bom, 3),
            _ => (Self::Utf8, 0),
        };
        let mut body = prefix[skip..].chain(input);
        let text = match encoding {
            Self::Utf8 | Self::Utf8Bom => Rope::from_reader(body).map_err(|error| {
                if error.kind() == io::ErrorKind::InvalidData {
                    invalid()
                } else {
                    error
                }
            })?,
            Self::Utf16Le | Self::Utf16Be => {
                let decode = match encoding {
                    Self::Utf16Le => u16::from_le_bytes,
                    _ => u16::from_be_bytes,
                };
                let mut rope = RopeBuilder::new();
                let mut bytes = Vec::with_capacity(BLOCK);
                let mut units = Vec::with_capacity(BLOCK / 2 + 1);
                let mut high_surrogate = None;
                loop {
                    bytes.clear();
                    if body.by_ref().take(BLOCK as u64).read_to_end(&mut bytes)? == 0 {
                        break;
                    }
                    let (pairs, tail) = bytes.as_chunks::<2>();
                    if !tail.is_empty() {
                        return Err(invalid());
                    }
                    units.clear();
                    units.extend(high_surrogate.take());
                    units.extend(pairs.iter().copied().map(decode));
                    if matches!(units.last(), Some(0xd800..=0xdbff)) {
                        high_surrogate = units.pop();
                    }
                    rope.append(&String::from_utf16(&units).map_err(|_| invalid())?);
                }
                if high_surrogate.is_some() {
                    return Err(invalid());
                }
                rope.finish()
            }
        };
        if text.chunks().any(|chunk| chunk.as_bytes().contains(&0)) {
            return Err(invalid());
        }
        Ok((encoding, text))
    }

    fn write(self, text: &Rope, mut output: impl Write) -> io::Result<()> {
        let bom: &[u8] = match self {
            Self::Utf8 => &[],
            Self::Utf8Bom => &[0xef, 0xbb, 0xbf],
            Self::Utf16Le => &[0xff, 0xfe],
            Self::Utf16Be => &[0xfe, 0xff],
        };
        output.write_all(bom)?;
        for chunk in text.chunks() {
            match self {
                Self::Utf8 | Self::Utf8Bom => output.write_all(chunk.as_bytes())?,
                Self::Utf16Le | Self::Utf16Be => {
                    for unit in chunk.encode_utf16() {
                        let bytes = match self {
                            Self::Utf16Le => unit.to_le_bytes(),
                            _ => unit.to_be_bytes(),
                        };
                        output.write_all(&bytes)?;
                    }
                }
            }
        }
        output.flush()
    }

    fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }
}

pub struct LineEdit {
    pub before: u64,
    pub after: u64,
    pub line: usize,
    pub column: usize,
}

#[derive(Default)]
pub struct Document {
    pub text: Rope,
    pub selection: Selection,
    pub history: History,
    pub line_edit: Option<LineEdit>,
    pub path: Option<PathBuf>,
    pub ending: LineEnding,
    encoding: Encoding,
}

impl Document {
    pub fn open(path: &Path) -> io::Result<Self> {
        if !std::fs::metadata(path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择普通文件",
            ));
        }
        let (encoding, text) = Encoding::read(File::open(path)?)?;
        let ending = LineEnding::detect(&text);
        Ok(Self {
            text,
            ending,
            encoding,
            path: Some(path.to_owned()),
            ..Self::default()
        })
    }

    // Only called after a Save command. Stream to the requested destination without a temp file.
    pub fn save(&mut self, path: PathBuf, create_new: bool) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true);
        if create_new {
            options.create_new(true);
        } else if !std::fs::metadata(&path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择普通文件",
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择普通文件",
            ));
        }

        // Truncate stale trailing bytes after the new content has been written.
        let mut output = BufWriter::new(file);
        self.encoding.write(&self.text, &mut output)?;
        use std::io::Seek;
        let length = output.stream_position()?;
        output.get_ref().set_len(length)?;
        output.get_ref().sync_all()?;
        self.path = Some(path);
        self.history.mark_saved();
        Ok(())
    }

    pub fn apply(&mut self, transaction: Transaction) {
        let before = self.history.version();
        let line = match transaction.changes.as_slice() {
            [change]
                if !change.removed.contains(['\r', '\n'])
                    && !change.inserted.contains(['\r', '\n']) =>
            {
                let line = self.text.char_to_line(change.start);
                Some((line, change.start - self.text.line_to_char(line)))
            }
            _ => None,
        };
        self.selection = transaction.after;
        transaction.apply(&mut self.text);
        self.history.push(transaction);
        self.line_edit = line.map(|(line, column)| LineEdit {
            before,
            after: self.history.version(),
            line,
            column,
        });
    }

    pub fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "未命名".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    pub fn encoding_label(&self) -> &'static str {
        self.encoding.label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_surrogate_pair_across_blocks_and_invalid_tails() {
        for (bom, encode) in [
            ([0xff, 0xfe], u16::to_le_bytes as fn(u16) -> [u8; 2]),
            ([0xfe, 0xff], u16::to_be_bytes),
        ] {
            let original = "x".repeat(32 * 1024 - 1) + "🙂中";
            let mut data = bom.to_vec();
            data.extend(original.encode_utf16().flat_map(encode));
            let (encoding, text) = Encoding::read(data.as_slice()).unwrap();
            assert_eq!(text, original.as_str());
            let mut output = Vec::new();
            encoding.write(&text, &mut output).unwrap();
            assert_eq!(data, output);

            for suffix in [
                vec![0],
                encode(0).to_vec(),
                encode(0xd800).to_vec(),
                encode(0xdc00).to_vec(),
            ] {
                let invalid = [bom.as_slice(), &suffix].concat();
                assert!(
                    matches!(Encoding::read(invalid.as_slice()), Err(e) if e.kind() == io::ErrorKind::InvalidData)
                );
            }
        }
    }
}
