//! Decompression of DEFLATE data (RFC 1951), and the checksum that a ZIP archive has
//! for it.

const MAX_CODE_LEN: usize = 15;
/// Codes up to this length are found with one step.
const FAST_LEN: usize = 9;
const LITERALS: usize = 288;
const DISTANCES: usize = 32;
const END_OF_BLOCK: usize = 256;
/// The order in which the lengths of the code length codes are stored.
const LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
/// The shortest match of each length symbol, and the number of extra bits.
const MATCH_LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
/// The distance symbols that exist.
const DISTANCE_SYMBOLS: u16 = 30;

type Decoded<T> = Result<T, &'static str>;

/// Decompress `input`, which must give exactly `len` bytes.
pub(crate) fn inflate(input: &[u8], len: usize) -> Decoded<Vec<u8>> {
    let mut output = Output {
        bytes: Vec::new(),
        len,
    };
    let reserved = output.bytes.try_reserve_exact(len);
    reserved.map_err(|_| "the data is too large")?;
    let mut bits = Bits {
        input,
        position: 0,
        buffer: 0,
        count: 0,
    };
    loop {
        let is_last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => output.extend(bits.stored()?)?,
            1 => {
                let mut lengths = [8; LITERALS];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let distances = Code::new(&[5; DISTANCES])?;
                block(&mut bits, &Code::new(&lengths)?, &distances, &mut output)?;
            }
            2 => {
                let (literals, distances) = dynamic_codes(&mut bits)?;
                block(&mut bits, &literals, &distances, &mut output)?;
            }
            _ => return Err("the data has an unknown kind of block"),
        }
        if is_last {
            break;
        }
    }
    if output.bytes.len() != len {
        return Err("the data is shorter than declared");
    }
    Ok(output.bytes)
}

struct Output {
    bytes: Vec<u8>,
    len: usize,
}

impl Output {
    fn check_room(&self, len: usize) -> Decoded<()> {
        if len > self.len - self.bytes.len() {
            return Err("the data is longer than declared");
        }
        Ok(())
    }

    fn extend(&mut self, bytes: &[u8]) -> Decoded<()> {
        self.check_room(bytes.len())?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    /// Repeat `len` bytes from `distance` bytes back, which can include new ones.
    fn repeat(&mut self, distance: usize, len: usize) -> Decoded<()> {
        self.check_room(len)?;
        let start = self.bytes.len().checked_sub(distance);
        let start = start.ok_or("the data refers to bytes before its start")?;
        if distance >= len {
            self.bytes.extend_from_within(start..start + len);
        } else {
            for position in start..start + len {
                self.bytes.push(self.bytes[position]);
            }
        }
        Ok(())
    }
}

/// The input as bits, of which the least significant one of a byte is the first.
struct Bits<'a> {
    input: &'a [u8],
    position: usize,
    /// The next bits. Those above `count` are zero.
    buffer: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn fill(&mut self) {
        while self.count <= u64::BITS - 8
            && let Some(&byte) = self.input.get(self.position)
        {
            self.buffer |= u64::from(byte) << self.count;
            self.position += 1;
            self.count += 8;
        }
    }

    fn skip(&mut self, count: u32) -> Decoded<()> {
        if count > self.count {
            return Err("the data is cut off");
        }
        self.buffer >>= count;
        self.count -= count;
        Ok(())
    }

    /// The next bits, at most 16.
    fn take(&mut self, count: u8) -> Decoded<u16> {
        self.fill();
        let value = self.buffer & ((1 << count) - 1);
        self.skip(count.into())?;
        Ok(value as u16)
    }

    /// The content of a stored block, which starts at the next whole byte.
    fn stored(&mut self) -> Decoded<&'a [u8]> {
        self.skip(self.count % 8)?;
        let len = self.take(16)?;
        if self.take(16)? != !len {
            return Err("a stored block has a wrong length");
        }
        let start = self.position - (self.count / 8) as usize;
        self.buffer = 0;
        self.count = 0;
        self.position = start + usize::from(len);
        let content = self.input.get(start..self.position);
        content.ok_or("the data is cut off")
    }
}

/// A prefix code. Codes of one length are consecutive, in the order of their symbols.
struct Code {
    /// The symbol and the code length, in the lowest four bits, for the next bits of the
    /// input, or zero if the code is longer or does not exist.
    fast: [u16; 1 << FAST_LEN],
    /// The number of codes of each length.
    counts: [u16; MAX_CODE_LEN + 1],
    /// The symbols in the order of their codes.
    symbols: [u16; LITERALS],
}

impl Code {
    fn new(lengths: &[u8]) -> Decoded<Self> {
        let mut counts = [0u16; MAX_CODE_LEN + 1];
        for &len in lengths {
            counts[usize::from(len)] += 1;
        }
        counts[0] = 0;
        let mut positions = [0u16; MAX_CODE_LEN + 1];
        let mut codes = [0u16; MAX_CODE_LEN + 1];
        let mut unused = 1i32;
        for len in 1..=MAX_CODE_LEN {
            unused = 2 * unused - i32::from(counts[len]);
            if unused < 0 {
                return Err("the data has too many codes of one length");
            }
            positions[len] = positions[len - 1] + counts[len - 1];
            codes[len] = (codes[len - 1] + counts[len - 1]) << 1;
        }
        // A code with one symbol leaves the other bit unused, and one can have no symbol.
        let used: u16 = counts.iter().sum();
        if unused > 0 && (used > 1 || used != counts[1]) {
            return Err("the data has an incomplete code");
        }
        let mut fast = [0; 1 << FAST_LEN];
        let mut symbols = [0; LITERALS];
        for (symbol, &len) in lengths.iter().enumerate() {
            let bits = usize::from(len);
            if bits == 0 {
                continue;
            }
            let symbol = symbol as u16;
            symbols[usize::from(positions[bits])] = symbol;
            positions[bits] += 1;
            if bits <= FAST_LEN {
                let first = codes[bits].reverse_bits() >> (u16::BITS - u32::from(len));
                for entry in fast[usize::from(first)..].iter_mut().step_by(1 << bits) {
                    *entry = symbol << 4 | u16::from(len);
                }
            }
            codes[bits] += 1;
        }
        Ok(Self {
            fast,
            counts,
            symbols,
        })
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Decoded<u16> {
        bits.fill();
        let entry = self.fast[bits.buffer as usize % (1 << FAST_LEN)];
        if entry != 0 {
            bits.skip(u32::from(entry & 15))?;
            return Ok(entry >> 4);
        }
        let (mut code, mut first, mut position) = (0, 0, 0);
        for len in 1..=MAX_CODE_LEN {
            code = code << 1 | (bits.buffer >> (len - 1)) as usize & 1;
            let count = usize::from(self.counts[len]);
            if code < first + count {
                bits.skip(len as u32)?;
                return Ok(self.symbols[position + code - first]);
            }
            position += count;
            first = (first + count) << 1;
        }
        Err("the data uses a code that does not exist")
    }
}

/// The codes for literals and lengths and for distances that a block starts with.
fn dynamic_codes(bits: &mut Bits<'_>) -> Decoded<(Code, Code)> {
    let literals = usize::from(bits.take(5)?) + 257;
    let distances = usize::from(bits.take(5)?) + 1;
    let stored = usize::from(bits.take(4)?) + 4;
    if literals > 286 || distances > 30 {
        return Err("the data has too many codes");
    }
    let mut lengths = [0; LENGTH_ORDER.len()];
    for &symbol in &LENGTH_ORDER[..stored] {
        lengths[symbol] = bits.take(3)? as u8;
    }
    let code = Code::new(&lengths)?;
    let mut lengths = Vec::with_capacity(literals + distances);
    while lengths.len() < literals + distances {
        let symbol = code.symbol(bits)?;
        let (len, count) = match symbol {
            16 => {
                let last = lengths.last().copied();
                let last = last.ok_or("the data repeats a code length before the first one")?;
                (last, 3 + bits.take(2)?)
            }
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            len => (len as u8, 1),
        };
        lengths.extend(std::iter::repeat_n(len, count.into()));
    }
    if lengths.len() > literals + distances {
        return Err("the data has too many codes");
    }
    let (literals, distances) = lengths.split_at(literals);
    if literals[END_OF_BLOCK] == 0 {
        return Err("a block of the data has no end");
    }
    Ok((Code::new(literals)?, Code::new(distances)?))
}

fn block(
    bits: &mut Bits<'_>,
    literals: &Code,
    distances: &Code,
    output: &mut Output,
) -> Decoded<()> {
    loop {
        let symbol = usize::from(literals.symbol(bits)?);
        if symbol < END_OF_BLOCK {
            output.extend(&[symbol as u8])?;
            continue;
        }
        if symbol == END_OF_BLOCK {
            return Ok(());
        }
        let &(shortest, extra) = MATCH_LENGTHS
            .get(symbol - END_OF_BLOCK - 1)
            .ok_or("the data has an unknown length")?;
        let len = usize::from(shortest) + usize::from(bits.take(extra)?);
        let distance = match distances.symbol(bits)? {
            symbol @ 0..4 => usize::from(symbol) + 1,
            symbol @ 4..DISTANCE_SYMBOLS => {
                let extra = (symbol / 2 - 1) as u8;
                let first = usize::from(2 + symbol % 2) << extra;
                first + usize::from(bits.take(extra)?) + 1
            }
            _ => return Err("the data has an unknown distance"),
        };
        output.repeat(distance, len)?;
    }
}

/// The CRC-32 of `bytes`.
pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = value >> 1 ^ if value & 1 == 1 { 0xedb8_8320 } else { 0 };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |sum, &byte| {
        sum >> 8 ^ TABLE[((sum ^ u32::from(byte)) & 0xff) as usize]
    })
}
