//! Reads a change of someone else before the library for shared files gets it. It may only
//! hold what our files are made of. Nothing in it can be nested without end, which would
//! use up the stack and end the app.

use crate::lock::Wrong;

const DEEPEST: u32 = 8;

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Wrong> {
        let (first, rest) = self.0.split_first().ok_or(Wrong)?;
        self.0 = rest;
        Ok(*first)
    }

    fn skip(&mut self, count: u64) -> Result<(), Wrong> {
        let count = usize::try_from(count).map_err(|_| Wrong)?;
        self.0 = self.0.get(count..).ok_or(Wrong)?;
        Ok(())
    }

    fn number(&mut self) -> Result<u64, Wrong> {
        let mut number = 0;
        for shift in (0..63).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Ok(number);
            }
        }
        Err(Wrong)
    }

    /// A text or bytes, which both start with their length.
    fn bytes(&mut self) -> Result<(), Wrong> {
        let count = self.number()?;
        self.skip(count)
    }

    fn id(&mut self) -> Result<(), Wrong> {
        self.number()?;
        self.number().map(|_| ())
    }

    fn value(&mut self, depth: u32) -> Result<(), Wrong> {
        if depth > DEEPEST {
            return Err(Wrong);
        }
        match self.byte()? {
            120 | 121 | 126 | 127 => Ok(()),
            // A whole number has its sign in the first byte, but ends in the same way.
            125 => self.number().map(|_| ()),
            124 => self.skip(4),
            122 | 123 => self.skip(8),
            116 | 119 => self.bytes(),
            117 => {
                let count = self.number()?;
                (0..count).try_for_each(|_| self.value(depth + 1))
            }
            118 => {
                let count = self.number()?;
                (0..count).try_for_each(|_| {
                    self.bytes()?;
                    self.value(depth + 1)
                })
            }
            _ => Err(Wrong),
        }
    }

    fn block(&mut self) -> Result<(), Wrong> {
        let info = self.byte()?;
        let kind = info & 0x1f;
        // Gaps, and what was deleted long ago.
        if kind == 0 || kind == 10 {
            return self.number().map(|_| ());
        }
        let (left, right) = (info & 0x80 != 0, info & 0x40 != 0);
        if left {
            self.id()?;
        }
        if right {
            self.id()?;
        }
        if !left && !right {
            match self.number()? {
                1 => self.bytes()?,
                _ => self.id()?,
            }
            if info & 0x20 != 0 {
                self.bytes()?;
            }
        }
        match kind {
            // Deleted.
            1 => self.number().map(|_| ()),
            // Bytes and texts.
            3 | 4 => self.bytes(),
            // Only maps and texts have others inside.
            7 => match self.number()? {
                1 | 2 => Ok(()),
                _ => Err(Wrong),
            },
            8 => {
                let count = self.number()?;
                (0..count).try_for_each(|_| self.value(0))
            }
            _ => Err(Wrong),
        }
    }
}

pub fn is_expected(change: &[u8]) -> Result<(), Wrong> {
    let mut reader = Reader(change);
    for _ in 0..reader.number()? {
        let blocks = reader.number()?;
        reader.id()?;
        for _ in 0..blocks {
            reader.block()?;
        }
    }
    for _ in 0..reader.number()? {
        reader.number()?;
        for _ in 0..reader.number()? {
            reader.id()?;
        }
    }
    if reader.0.is_empty() {
        Ok(())
    } else {
        Err(Wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_is_nested_without_end() {
        let with = |value: &[u8]| {
            // One block of client 1 in the map "m", under the key "k".
            let mut change = vec![1, 1, 1, 0, 0x28, 1, 1, b'm', 1, b'k', 1];
            change.extend_from_slice(value);
            change.push(0);
            is_expected(&change)
        };
        assert_eq!(with(&[125, 5]), Ok(()));
        assert_eq!(with(&[119, 2, b'h', b'i']), Ok(()));
        assert_eq!(with(&[119, 9, b'h', b'i']), Err(Wrong));
        let mut deep = [117, 1].repeat(1_000_000);
        deep.push(126);
        assert_eq!(with(&deep), Err(Wrong));
        assert_eq!(is_expected(&[]), Err(Wrong));
        assert_eq!(is_expected(&[0xff; 20]), Err(Wrong));
    }
}
