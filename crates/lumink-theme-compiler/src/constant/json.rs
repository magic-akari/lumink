//! Allocation-free readers for the values used by native theme JSON.

#[derive(Clone, Copy)]
pub(super) struct JsonString<'a> {
    raw: &'a [u8],
}

impl<'a> JsonString<'a> {
    pub const fn matches(self, expected: &str) -> bool {
        let mut chars = self.chars();
        let mut i = 0;
        while let Some(code) = chars.next() {
            if i == expected.len() || code != expected.as_bytes()[i] as u32 {
                return false;
            }
            i += 1;
        }
        i == expected.len()
    }

    pub const fn decoded_len(self) -> usize {
        let mut chars = self.chars();
        let mut length = 0;
        while let Some(code) = chars.next() {
            length += match code {
                0..=0x7f => 1,
                0x80..=0x7ff => 2,
                0x800..=0xffff => 3,
                _ => 4,
            };
        }
        length
    }

    pub const fn is_blank(self) -> bool {
        let mut chars = self.chars();
        while let Some(code) = chars.next() {
            if !matches!(code, 9..=13 | 32 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200a
                | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000)
            {
                return false;
            }
        }
        true
    }

    pub const fn contains(self, byte: u8) -> bool {
        let mut chars = self.chars();
        while let Some(code) = chars.next() {
            if code == byte as u32 {
                return true;
            }
        }
        false
    }

    pub const fn write(self, output: &mut [u8], mut offset: usize) -> usize {
        let mut chars = self.chars();
        while let Some(code) = chars.next() {
            let (head, continuation) = match code {
                0..=0x7f => (code as u8, 0),
                0x80..=0x7ff => (0xc0 | (code >> 6) as u8, 1),
                0x800..=0xffff => (0xe0 | (code >> 12) as u8, 2),
                _ => (0xf0 | (code >> 18) as u8, 3),
            };
            output[offset] = head;
            offset += 1;
            let mut remaining = continuation;
            while remaining > 0 {
                remaining -= 1;
                output[offset] = 0x80 | ((code >> (remaining * 6)) & 0x3f) as u8;
                offset += 1;
            }
        }
        offset
    }

    pub const fn chars(self) -> Chars<'a> {
        Chars {
            raw: self.raw,
            position: 0,
        }
    }
}

pub(super) struct Chars<'a> {
    raw: &'a [u8],
    position: usize,
}

impl Chars<'_> {
    const fn byte(&mut self) -> u8 {
        assert!(self.position < self.raw.len(), "truncated JSON escape");
        let byte = self.raw[self.position];
        self.position += 1;
        byte
    }

    const fn hex_quad(&mut self) -> u32 {
        let mut result = 0;
        let mut i = 0;
        while i < 4 {
            result = result * 16 + hex(self.byte()) as u32;
            i += 1;
        }
        result
    }

    pub const fn next(&mut self) -> Option<u32> {
        if self.position == self.raw.len() {
            return None;
        }
        let byte = self.byte();
        let code = match byte {
            b'\\' => match self.byte() {
                b'"' => b'"' as u32,
                b'\\' => b'\\' as u32,
                b'/' => b'/' as u32,
                b'b' => 8,
                b'f' => 12,
                b'n' => 10,
                b'r' => 13,
                b't' => 9,
                b'u' => {
                    let high = self.hex_quad();
                    if high >= 0xd800 && high <= 0xdbff {
                        assert!(
                            self.byte() == b'\\' && self.byte() == b'u',
                            "missing low surrogate"
                        );
                        let low = self.hex_quad();
                        assert!(low >= 0xdc00 && low <= 0xdfff, "invalid low surrogate");
                        0x10000 + ((high - 0xd800) << 10) + low - 0xdc00
                    } else {
                        assert!(high < 0xdc00 || high > 0xdfff, "unpaired low surrogate");
                        high
                    }
                }
                _ => panic!("invalid JSON escape"),
            },
            0..=31 => panic!("unescaped control character in JSON string"),
            32..=127 => byte as u32,
            _ => {
                // The input is &str, so unescaped UTF-8 is already valid.
                let (mut code, mut remaining) = if byte < 0xe0 {
                    ((byte & 0x1f) as u32, 1)
                } else if byte < 0xf0 {
                    ((byte & 0xf) as u32, 2)
                } else {
                    ((byte & 7) as u32, 3)
                };
                while remaining > 0 {
                    code = (code << 6) | (self.byte() & 0x3f) as u32;
                    remaining -= 1;
                }
                code
            }
        };
        Some(code)
    }
}

pub(super) const fn hex(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("expected a hexadecimal digit"),
    }
}

pub(super) struct Reader<'a> {
    input: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub const fn new(input: &'a str) -> Self {
        Self {
            input: input.as_bytes(),
            position: 0,
        }
    }

    pub const fn peek(&mut self) -> Option<u8> {
        while self.position < self.input.len()
            && matches!(self.input[self.position], b' ' | b'\n' | b'\r' | b'\t')
        {
            self.position += 1;
        }
        if self.position == self.input.len() {
            None
        } else {
            Some(self.input[self.position])
        }
    }

    pub const fn expect(&mut self, expected: u8) {
        match self.peek() {
            Some(byte) if byte == expected => self.position += 1,
            _ => panic!("unexpected token in theme JSON"),
        }
    }

    pub const fn literal(&mut self, expected: &str) {
        self.peek();
        let mut i = 0;
        while i < expected.len() {
            assert!(
                self.position < self.input.len()
                    && self.input[self.position] == expected.as_bytes()[i],
                "invalid JSON literal"
            );
            self.position += 1;
            i += 1;
        }
    }

    pub const fn string(&mut self) -> JsonString<'a> {
        self.expect(b'"');
        let start = self.position;
        while self.position < self.input.len() {
            match self.input[self.position] {
                b'"' => {
                    let raw = self
                        .input
                        .split_at(start)
                        .1
                        .split_at(self.position - start)
                        .0;
                    self.position += 1;
                    let string = JsonString { raw };
                    // Validate escapes even for strings not emitted in the binary.
                    string.decoded_len();
                    return string;
                }
                b'\\' => self.position += 2,
                0..=31 => panic!("unescaped control character in JSON string"),
                _ => self.position += 1,
            }
        }
        panic!("unterminated JSON string")
    }

    /// Read the next member of an object whose opening brace was consumed.
    pub const fn key(&mut self, first: &mut bool) -> Option<JsonString<'a>> {
        if matches!(self.peek(), Some(b'}')) {
            self.position += 1;
            return None;
        }
        if !*first {
            self.expect(b',');
        }
        *first = false;
        let key = self.string();
        self.expect(b':');
        Some(key)
    }
}
