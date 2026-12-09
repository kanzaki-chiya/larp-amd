use super::{Bin, Inst, Lower, Reg, V, Why, pred};

impl Lower<'_> {
    pub(super) fn perm_constant(&mut self, a: V, b: V, sel: u32) -> V {
        let c = self.cur;
        let k = |l: &mut Self, x: u32| l.s.m.i32(x);
        let mut r = k(self, 0);
        for i in 0..4 {
            let pick = sel >> (8 * i) & 0xFF;
            let byte = match pick {
                0..=7 => {
                    let (src, n) = if pick < 4 { (b, pick) } else { (a, pick - 4) };
                    let sh = k(self, 8 * n);
                    let t = self.s.m.bin(c, Bin::LShr, src, sh);
                    let ff = k(self, 0xFF);
                    self.s.m.bin(c, Bin::And, t, ff)
                }
                8..=11 => {
                    let src = if pick < 10 { b } else { a };
                    let bit = if pick % 2 == 0 { 15 } else { 31 };
                    let left = k(self, 31 - bit);
                    let t = self.s.m.bin(c, Bin::Shl, src, left);
                    let k31 = k(self, 31);
                    let t = self.s.m.bin(c, Bin::AShr, t, k31);
                    let ff = k(self, 0xFF);
                    self.s.m.bin(c, Bin::And, t, ff)
                }
                12 => continue,
                _ => k(self, 0xFF),
            };
            let at = k(self, 8 * i);
            let byte = self.s.m.bin(c, Bin::Shl, byte, at);
            r = self.s.m.bin(c, Bin::Or, r, byte);
        }
        r
    }

    pub(super) fn perm_dynamic(&mut self, a: V, b: V, sv: V) -> V {
        let c = self.cur;
        let k = |l: &mut Self, x: u32| l.s.m.i32(x);
        let mut r = k(self, 0);
        for i in 0..4u32 {
            let (sh, ff) = (k(self, 8 * i), k(self, 0xFF));
            let sel = self.s.m.bin(c, Bin::LShr, sv, sh);
            let sel = self.s.m.bin(c, Bin::And, sel, ff);
            // Select a dword and a byte within it.
            // Later selects handle codes 8 and above.
            let four = k(self, 4);
            let zero = k(self, 0);
            let high = self.s.m.bin(c, Bin::And, sel, four);
            let high = self.s.m.cmp(c, pred::NE, high, zero);
            let word = self.s.m.select(c, high, a, b);
            let three = k(self, 3);
            let index = self.s.m.bin(c, Bin::And, sel, three);
            let bits = self.s.m.bin(c, Bin::Shl, index, three);
            let x = self.s.m.bin(c, Bin::LShr, word, bits);
            let mut byte = self.s.m.bin(c, Bin::And, x, ff);
            // 8-11: the sign of bytes 1, 3 of src1, then of src0.
            for (n, src, bit) in [(8, b, 15), (9, b, 31), (10, a, 15), (11, a, 31)]
            {
                let left = k(self, 31 - bit);
                let t = self.s.m.bin(c, Bin::Shl, src, left);
                let k31 = k(self, 31);
                let t = self.s.m.bin(c, Bin::AShr, t, k31);
                let t = self.s.m.bin(c, Bin::And, t, ff);
                let kn = k(self, n);
                let is = self.s.m.cmp(c, pred::EQ, sel, kn);
                byte = self.s.m.select(c, is, t, byte);
            }
            let (k12, z) = (k(self, 12), k(self, 0));
            let is12 = self.s.m.cmp(c, pred::EQ, sel, k12);
            byte = self.s.m.select(c, is12, z, byte);
            let above = self.s.m.cmp(c, pred::IUGT, sel, k12);
            byte = self.s.m.select(c, above, ff, byte);
            let at = k(self, 8 * i);
            let byte = self.s.m.bin(c, Bin::Shl, byte, at);
            r = self.s.m.bin(c, Bin::Or, r, byte);
        }
        r
    }

    pub(super) fn indexed_read(&mut self, inst: &Inst, m0: V, sreg: u8) -> Result<V, Why> {
        let c = self.cur;
        let mut r = self.s.m.i32(0);
        for k in 0..=255u8.saturating_sub(sreg) {
            let Some(x) = inst.read(Reg::V(sreg + k)) else {
                break;
            };
            let x = self.i32_of(x)?;
            let kk = self.s.m.i32(u32::from(k));
            let is = self.s.m.cmp(c, pred::EQ, m0, kk);
            r = self.s.m.select(c, is, x, r);
        }
        Ok(r)
    }
}
