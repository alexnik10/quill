//! The text color themes and style files are written in: `name: value;`
//! pairs with `//` and `/* */` comments. This reads the pairs and their
//! lines; what a name or a value may be is the caller's business.
#![deny(clippy::indexing_slicing)]

/// What the two kinds of file do differently.
#[derive(Clone, Copy)]
pub struct Rules {
    pub name_byte: fn(u8) -> bool,
    /// `"quoted text"` may hold `;`, `//` and `/*`.
    pub quotes: bool,
}

/// One pair. The value is everything up to its `;`, trimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair<'a> {
    pub line: u32,
    pub name: &'a [u8],
    pub value: &'a [u8],
}

/// Where the text stops being pairs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairError {
    NoName { line: u32 },
    NoColon { line: u32, name: String },
    NoValue { line: u32, name: String },
    NoEnd { line: u32, name: String },
}

/// `text` with every comment turned into spaces, so lines keep their
/// numbers. A comment that never closes runs to the end; `open_comment` is
/// the line it starts on.
pub struct Uncommented {
    data: Vec<u8>,
    pub open_comment: Option<u32>,
}

impl Uncommented {
    pub fn new(text: &[u8], rules: Rules) -> Self {
        #[derive(Clone, Copy)]
        enum In {
            Text,
            Quote,
            Line,
            Block { since: u32 },
        }
        let mut data = Vec::with_capacity(text.len());
        let mut place = In::Text;
        let mut line = 1u32;
        let mut bytes = text.iter().copied().peekable();
        while let Some(byte) = bytes.next() {
            let next = bytes.peek().copied();
            let (kept, then) = match (place, byte, next) {
                (In::Text, b'/', Some(b'/')) => (b' ', In::Line),
                (In::Text, b'/', Some(b'*')) => {
                    // Its star may not close it too.
                    bytes.next();
                    data.push(b' ');
                    (b' ', In::Block { since: line })
                }
                (In::Text, b'"', _) if rules.quotes => (byte, In::Quote),
                (In::Text, ..) => (byte, In::Text),
                (In::Quote, b'\\', Some(escaped)) if escaped != b'\n' => {
                    data.push(byte);
                    bytes.next();
                    (escaped, In::Quote)
                }
                // Quoted text ends with its line at the latest.
                (In::Quote, b'"' | b'\n', _) => (byte, In::Text),
                (In::Quote, ..) => (byte, In::Quote),
                (In::Line, b'\n', _) => (byte, In::Text),
                (In::Line, ..) => (b' ', In::Line),
                (In::Block { .. }, b'*', Some(b'/')) => {
                    bytes.next();
                    data.push(b' ');
                    (b' ', In::Text)
                }
                (In::Block { .. }, b'\n', _) => (byte, place),
                (In::Block { .. }, ..) => (b' ', place),
            };
            if byte == b'\n' {
                line = line.saturating_add(1);
            }
            data.push(kept);
            place = then;
        }
        Self {
            data,
            open_comment: match place {
                In::Block { since } => Some(since),
                In::Text | In::Quote | In::Line => None,
            },
        }
    }

    pub fn pairs(&self, rules: Rules) -> Pairs<'_> {
        Pairs {
            rest: &self.data,
            line: 1,
            rules,
        }
    }
}

/// The pairs in file order, ending after the first error.
pub struct Pairs<'a> {
    rest: &'a [u8],
    line: u32,
    rules: Rules,
}

impl<'a> Pairs<'a> {
    /// Take the bytes before the first one `stop` answers for.
    fn take_until(&mut self, mut stop: impl FnMut(u8) -> bool) -> &'a [u8] {
        let end = self
            .rest
            .iter()
            .position(|byte| stop(*byte))
            .unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at_checked(end).unwrap_or((self.rest, &[]));
        self.rest = rest;
        let lines = taken.iter().filter(|byte| **byte == b'\n').count();
        self.line = self
            .line
            .saturating_add(u32::try_from(lines).unwrap_or(u32::MAX));
        taken
    }

    fn skip_space(&mut self) {
        self.take_until(|byte| !byte.is_ascii_whitespace());
    }

    fn eat(&mut self, wanted: u8) -> bool {
        match self.rest.split_first() {
            Some((byte, rest)) if *byte == wanted => {
                self.rest = rest;
                true
            }
            _ => false,
        }
    }

    fn pair(&mut self) -> Result<Pair<'a>, PairError> {
        let line = self.line;
        let is_name = self.rules.name_byte;
        let name = self.take_until(|byte| !is_name(byte));
        if name.is_empty() {
            return Err(PairError::NoName { line });
        }
        let named = || String::from_utf8_lossy(name).into_owned();
        self.skip_space();
        if !self.eat(b':') {
            return Err(PairError::NoColon {
                line,
                name: named(),
            });
        }
        self.skip_space();
        if self.rest.is_empty() {
            return Err(PairError::NoValue {
                line,
                name: named(),
            });
        }
        let quotes = self.rules.quotes;
        let (mut quoted, mut escaped) = (false, false);
        let value = self.take_until(|byte| {
            if escaped {
                escaped = false;
                return false;
            }
            match byte {
                b'"' if quotes => quoted = !quoted,
                b'\\' if quoted => escaped = true,
                b'\n' => quoted = false,
                b';' => return !quoted,
                _ => {}
            }
            false
        });
        if !self.eat(b';') {
            return Err(PairError::NoEnd {
                line,
                name: named(),
            });
        }
        Ok(Pair {
            line,
            name,
            value: value.trim_ascii_end(),
        })
    }
}

impl<'a> Iterator for Pairs<'a> {
    type Item = Result<Pair<'a>, PairError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.skip_space();
        if self.rest.is_empty() {
            return None;
        }
        let pair = self.pair();
        if pair.is_err() {
            self.rest = &[];
        }
        Some(pair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        name_byte: |byte| byte.is_ascii_alphanumeric(),
        quotes: true,
    };

    fn read(text: &str) -> Vec<Result<(u32, String, String), PairError>> {
        let text = Uncommented::new(text.as_bytes(), RULES);
        text.pairs(RULES)
            .map(|pair| {
                pair.map(|pair| {
                    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
                    (pair.line, text(pair.name), text(pair.value))
                })
            })
            .collect()
    }

    fn pair(line: u32, name: &str, value: &str) -> Result<(u32, String, String), PairError> {
        Ok((line, name.into(), value.into()))
    }

    #[test]
    fn pairs_keep_their_lines_past_comments_of_both_kinds() {
        assert_eq!(
            read("// one\na: 1; /* two\nthree */ b\n:\n 2 // x\n;\n\nc: 3 4;"),
            [pair(2, "a", "1"), pair(3, "b", "2"), pair(8, "c", "3 4")]
        );
    }

    #[test]
    fn quoted_text_hides_comments_and_ends() {
        assert_eq!(
            read(r#"a: "x; // y /* z \" ;"; b: 1;"#),
            [pair(1, "a", r#""x; // y /* z \" ;""#), pair(1, "b", "1")]
        );
    }

    #[test]
    fn an_error_ends_the_pairs() {
        assert_eq!(
            read("a: 1;\n: 2; c: 3;"),
            [pair(1, "a", "1"), Err(PairError::NoName { line: 2 })]
        );
        let name = || "a".to_string();
        assert_eq!(
            read("a 1;"),
            [Err(PairError::NoColon {
                line: 1,
                name: name()
            })]
        );
        assert_eq!(
            read("a: "),
            [Err(PairError::NoValue {
                line: 1,
                name: name()
            })]
        );
        assert_eq!(
            read("\na: 1"),
            [Err(PairError::NoEnd {
                line: 2,
                name: name()
            })]
        );
    }

    #[test]
    fn an_open_comment_is_reported_with_its_line() {
        assert_eq!(
            Uncommented::new(b"a: 1;\n/* b", RULES).open_comment,
            Some(2)
        );
        assert_eq!(Uncommented::new(b"/* b */", RULES).open_comment, None);
        assert_eq!(Uncommented::new(b"/*/", RULES).open_comment, Some(1));
    }
}
