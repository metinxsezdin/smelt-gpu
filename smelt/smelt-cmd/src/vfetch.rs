//! The guest's vertex buffers written into a compiled vertex program's PDS data (Vulkan vertex fetch, UI-PASSES-PLAN
//! step 4). The vendor compiles the pipeline through a scratch draw; its vertex PDS code names every word of the data
//! that belongs to a binding, so nothing here assumes a fixed offset.
//!
//! Fetch word (VERTEX-NOTES 10.3): bits 20-26 stride as a 32-bit word index, 7-10 base and 0-3 control as 64-bit register
//! indices, 4-6 = 1, bit 15 instance rate. Every index counts the 4 words the hardware preloads (vertex id, instance id, ..)
//! in front of the data: data word = index - 4.
//! A record that steps every 2 to 255 instances (capvin): three words divide the instance number by a data word, and the fetches behind them have bit 16 in place of bit 15.
//! Data: one stride word per binding; per binding {address, size to the end of the buffer, 0}; per fetch {address + attribute
//! offset} only when that offset is not 0; per fetch {last << 31 | first register << 13 | words, pair register << 1 | 1}. The
//! control's second word names the binding's {address, size} pair.
//! Address = buffer + bind offset, size = buffer end - address: `tests/multi_grabs.rs` checks it on the recorded iOS
//! streams (every fetch of one buffer gives one buffer end), and rebuilds every fetch of cap5 / cap17 (strides 8 to 24).

/// Words the PDS hardware puts in front of a vertex program's data.
pub const PRELOAD: usize = 4;

/// A vertex buffer bound for one draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub stride: u32,
    /// The buffer's address plus the bind offset (Metal `setVertexBuffer:offset:`).
    pub va: u64,
    /// Bytes from `va` to the end of the buffer.
    pub size: u32,
}

/// One fetch instruction: which data words it uses (indices into the data block) and what it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    /// Index into [`Layout::bindings`].
    pub binding: usize,
    /// Data word of its 64-bit address.
    pub addr: usize,
    /// Attribute offset in the vertex.
    pub offset: u32,
    /// Words fetched and the first unified register they go to.
    pub words: u32,
    pub reg: u32,
    pub instance: bool,
    /// Data word with the number of instances that share a record; None: one instance, or no instance rate.
    pub step: Option<usize>,
}

/// The words that divide the instance number by a data word, the middle one with that word's index from bit 5 up. Two indices were captured (with 10 and 4 steps), no other is taken.
const DIVIDE: (u32, u32, u32) = (0xc160_8042, 0xd3b0_8002, 0xc061_0042);
const DIVISORS: [u32; 2] = [5, 18];

/// One binding's words in the data block: the stride, and the {address, address high, size, 0} pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub stride: usize,
    pub pair: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// In the vendor's binding order (measured for one and two bindings).
    pub bindings: Vec<Slot>,
    pub fetches: Vec<Fetch>,
}

impl Layout {
    /// The data words that [`bind`] writes, as (index, bits of address: true / plain value: false).
    pub fn written(&self) -> Vec<(usize, bool)> {
        let mut v: Vec<(usize, bool)> = Vec::new();
        for b in &self.bindings {
            v.extend([(b.stride, false), (b.pair, true), (b.pair + 1, true), (b.pair + 2, false)]);
        }
        for f in &self.fetches {
            v.extend([(f.addr, true), (f.addr + 1, true)]);
        }
        v.sort();
        v.dedup();
        v
    }
}

fn at(d: &[u32], i: usize) -> Result<u32, String> {
    d.get(i).copied().ok_or_else(|| format!("refused: vertex fetch names data word {i} of {}", d.len()))
}
fn q(d: &[u32], i: usize) -> Result<u64, String> {
    Ok(at(d, i)? as u64 | (at(d, i + 1)? as u64) << 32)
}

/// Which words of `data` (a compiled draw's vertex PDS data, without the preload) hold the vertex buffers, read from its
/// code. No fetch instruction: an empty layout (the program loads its vertices itself).
pub fn layout(code: &[u32], data: &[u32]) -> Result<Layout, String> {
    let reg = |x: u32| (2 * x as usize).checked_sub(PRELOAD).ok_or_else(|| format!("refused: vertex fetch register q{x} is a preloaded one"));
    let mut l = Layout::default();
    let (mut step, mut skip) = (None, 0);
    for (n, &x) in code.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if x == DIVIDE.0 {
            let i = DIVISORS.into_iter().find(|i| code.get(n + 1) == Some(&(DIVIDE.1 | i << 5)) && code.get(n + 2) == Some(&DIVIDE.2));
            let i = i.filter(|_| step.is_none()).ok_or_else(|| format!("refused: vertex PDS word {n} {x:08x} begins no captured division"))? as usize - PRELOAD;
            if !(2..=255).contains(&at(data, i)?) {
                return Err(format!("refused: a vertex buffer that steps every {} instances (captures: 2 to 255)", at(data, i)?));
            }
            (step, skip) = (Some(i), 2);
            continue;
        }
        if x >> 28 == 0xf {
            if x >> 26 & 1 == 1 {
                break;
            }
            continue;
        }
        // Bits 4-6 are 1 and the bits of no field are 0 in every capture.
        let divided = x >> 16 & 1 == 1;
        if x >> 27 != 0 || x >> 4 & 7 != 1 || x & 0x000e_7800 != 0 || divided != step.is_some() || divided && x >> 15 & 1 == 1 {
            return Err(format!("refused: vertex PDS word {n} {x:08x} is not a decoded fetch"));
        }
        let stride = (x >> 20 & 0x7f) as usize;
        let stride = stride.checked_sub(PRELOAD).ok_or_else(|| format!("refused: vertex fetch stride word {stride} is a preloaded one"))?;
        let (addr, ctrl) = (reg(x >> 7 & 0xf)?, reg(x & 0xf)?);
        let (c, hi) = (at(data, ctrl)?, at(data, ctrl + 1)?);
        if hi & 1 != 1 || hi >> 1 > 0xf {
            return Err(format!("refused: vertex fetch control {c:08x} {hi:08x} names no address pair"));
        }
        let pair = reg(hi >> 1)?;
        if at(data, pair + 3)? != 0 {
            return Err(format!("refused: vertex buffer size {:08x} {:08x} is over 32 bits (not measured)", at(data, pair + 2)?, at(data, pair + 3)?));
        }
        let slot = Slot { stride, pair };
        let binding = l.bindings.iter().position(|b| *b == slot).unwrap_or_else(|| {
            l.bindings.push(slot);
            l.bindings.len() - 1
        });
        let offset = q(data, addr)?.checked_sub(q(data, pair)?).filter(|&o| o < 0x1_0000).ok_or("refused: vertex fetch address below its buffer")?;
        l.fetches.push(Fetch { binding, addr, offset: offset as u32, words: c & 0xfff, reg: c >> 13 & 0xfff, instance: divided || x >> 15 & 1 == 1, step });
    }
    // The vendor gives the bindings their stride words in binding order.
    let mut order: Vec<usize> = (0..l.bindings.len()).collect();
    order.sort_by_key(|&i| l.bindings[i].stride);
    l.bindings = order.iter().map(|&i| l.bindings[i]).collect();
    for f in &mut l.fetches {
        f.binding = order.iter().position(|&i| i == f.binding).unwrap();
    }
    if l.bindings.len() > 3 {
        return Err(format!("refused: {} vertex bindings (captures have 1 to 3)", l.bindings.len()));
    }
    Ok(l)
}

/// Writes the guest's `bufs` (one per [`Layout::bindings`] entry, in that order) into `data`.
pub fn bind(l: &Layout, data: &mut [u32], bufs: &[Buffer]) -> Result<(), String> {
    if bufs.len() != l.bindings.len() {
        return Err(format!("refused: {} vertex buffers for a program with {} bindings", bufs.len(), l.bindings.len()));
    }
    let mut put = |i: usize, x: u32| -> Result<(), String> {
        *data.get_mut(i).ok_or_else(|| format!("refused: vertex data word {i} missing"))? = x;
        Ok(())
    };
    for (k, (s, b)) in l.bindings.iter().zip(bufs).enumerate() {
        if b.stride == 0 || b.stride % 4 != 0 {
            return Err(format!("refused: vertex binding {k} stride {} (measured: 8 to 48, whole words)", b.stride));
        }
        if b.va == 0 || b.va % 4 != 0 {
            return Err(format!("refused: vertex binding {k} address {:#x} (unbound or not on a word)", b.va));
        }
        let need = l.fetches.iter().filter(|f| f.binding == k).map(|f| f.offset + 4 * f.words).max().unwrap_or(0);
        if b.size < need {
            return Err(format!("refused: vertex binding {k} has {} bytes, one vertex reads {need}", b.size));
        }
        put(s.stride, b.stride)?;
        put(s.pair, b.va as u32)?;
        put(s.pair + 1, (b.va >> 32) as u32)?;
        put(s.pair + 2, b.size)?;
    }
    for f in &l.fetches {
        let a = bufs[f.binding].va + f.offset as u64;
        put(f.addr, a as u32)?;
        put(f.addr + 1, (a >> 32) as u32)?;
    }
    Ok(())
}

/// The buffers bound in `data` (the inverse of [`bind`]).
pub fn read(l: &Layout, data: &[u32]) -> Result<Vec<Buffer>, String> {
    l.bindings.iter().map(|s| Ok(Buffer { stride: at(data, s.stride)?, va: q(data, s.pair)?, size: at(data, s.pair + 2)? })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// iOS's own form (one binding, two attributes, addresses made up): both addresses follow the buffer.
    #[test]
    fn both_addresses_follow_the_buffer() {
        let code = [0x0040_0195, 0x0040_0317, 0xfc00_2842];
        let mut d = vec![0x30, 0, 0x1000, 0x80, 0x500, 0, 4, 7, 0x1020, 0x80, 0x8000_8002, 7, 0x1234, 0x12];
        let l = layout(&code, &d).unwrap();
        assert_eq!(l.bindings, [Slot { stride: 0, pair: 2 }]);
        assert_eq!(l.fetches[1], Fetch { binding: 0, addr: 8, offset: 0x20, words: 2, reg: 4, instance: false, step: None });
        let b = Buffer { stride: 0x40, va: 0x81_0000_2300, size: 0x700 };
        bind(&l, &mut d, &[b]).unwrap();
        assert_eq!(d, [0x40, 0, 0x2300, 0x81, 0x700, 0, 4, 7, 0x2320, 0x81, 0x8000_8002, 7, 0x1234, 0x12]);
        assert_eq!(read(&l, &d).unwrap(), [b]);
        for bad in [Buffer { stride: 0, ..b }, Buffer { va: 0, ..b }, Buffer { va: 0x81_0000_2301, ..b }, Buffer { size: 0x20, ..b }] {
            assert!(bind(&l, &mut d, &[bad]).unwrap_err().starts_with("refused"));
        }
        assert!(bind(&l, &mut d, &[]).is_err());
        assert!(layout(&[0x1040_0195], &d).is_err());
        assert_eq!(layout(&[0xf000_2301, 0xfc00_281a], &d), Ok(Layout::default()));
    }

    /// capvin `ft_8`: a mask per vertex, two words per instance, and ten words of a record every 8 instances; addresses made up.
    #[test]
    fn a_record_every_few_instances() {
        let code = [0x0040_0195, 0x0050_8318, 0xc160_8042, 0xd3b0_8242, 0xc061_0042, 0x0131_051c, 0x0131_069e, 0xfc01_007a];
        let d = vec![16, 8, 0x4000, 0x80, 0x30, 0, 4, 7, 0x8000, 0x80, 0xf000, 0, 0x8002, 0xd, 8, 40, 0x9000, 0x80, 0xe000, 0, 0xc008, 0x15, 0x9020, 0x80, 0x8001_c002, 0x15, 0x1234, 2];
        let l = layout(&code, &d).unwrap();
        assert_eq!(l.bindings, [Slot { stride: 0, pair: 2 }, Slot { stride: 1, pair: 8 }, Slot { stride: 15, pair: 16 }]);
        let f = |binding, addr, offset, words, reg, instance, step| Fetch { binding, addr, offset, words, reg, instance, step };
        assert_eq!(l.fetches, [f(0, 2, 0, 4, 0, false, None), f(1, 8, 0, 2, 4, true, None), f(2, 16, 0, 8, 6, true, Some(14)), f(2, 22, 0x20, 2, 14, true, Some(14))]);
        let mut e = d.clone();
        bind(&l, &mut e, &read(&l, &d).unwrap()).unwrap();
        assert_eq!(e, d);
        // Another step, no step, a division of another word, half a division, and a fetch without the division it names.
        for (i, x, ok) in [(14, 2, true), (14, 255, true), (14, 1, false), (14, 256, false)] { let mut e = d.clone(); e[i] = x; assert_eq!(layout(&code, &e).is_ok(), ok, "{x}"); }
        for (i, x) in [(3, 0xd3b0_8262), (4, 0), (2, 0x0131_051c), (5, 0x0131_851c)] { let mut c = code; c[i] = x; assert!(layout(&c, &d).unwrap_err().starts_with("refused"), "{x:08x}"); }
    }
}
