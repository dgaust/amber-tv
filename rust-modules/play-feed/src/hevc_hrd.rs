//! hevc_hrd — the HRD timing of an HEVC stream, and the buffering-period SEI a stream that declares it
//! must carry.
//!
//! A stream whose SPS says `nal_hrd_parameters_present_flag` is promising a buffering-period SEI
//! (payload type 0) on every IRAP access unit. An NVENC re-encode writes the HRD parameters into the VUI
//! and no such SEI, and the Dolby Vision demuxer of webOS 4.10.2 (`libdv_ves_dmx_m.so`) faults on it a
//! few seconds in. Measured on a clip of a failing file: the unchanged clip crashes, the clip with its
//! HRD parameters removed plays, and the clip with a buffering-period SEI added to its keyframes plays.
//! [`parse_sps_hrd`] reads what the SEI has to match out of the SPS and [`buffering_period_sei`] builds it.

/// The fields of an SPS's `hrd_parameters()` a buffering-period SEI is written against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hrd {
    pub sps_id: u32,
    pub nal: bool,
    pub vcl: bool,
    pub sub_pic: bool,
    /// `cpb_cnt_minus1 + 1` of the highest sub-layer.
    pub cpb_cnt: u32,
    pub initial_delay_bits: u32,
    pub au_delay_bits: u32,
}

/// Remove the emulation-prevention bytes (`00 00 03` -> `00 00`).
pub fn unescape(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut zeros = 0;
    for &c in b {
        if zeros >= 2 && c == 3 {
            zeros = 0;
            continue;
        }
        zeros = if c == 0 { zeros + 1 } else { 0 };
        out.push(c);
    }
    out
}

fn escape(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 4);
    let mut zeros = 0;
    for &c in b {
        if zeros >= 2 && c <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(c);
        zeros = if c == 0 { zeros + 1 } else { 0 };
    }
    out
}

struct Bits<'a> {
    b: &'a [u8],
    p: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u64;
        for _ in 0..n {
            let byte = *self.b.get(self.p >> 3)?;
            v = (v << 1) | u64::from((byte >> (7 - (self.p & 7))) & 1);
            self.p += 1;
        }
        Some(v as u32)
    }
    fn flag(&mut self) -> Option<bool> {
        self.u(1).map(|v| v == 1)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.u(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1 + u64::from(self.u(zeros)?)) as u32)
    }
    fn se(&mut self) -> Option<()> {
        self.ue().map(|_| ())
    }
    fn skip(&mut self, n: u32) -> Option<()> {
        self.u(n).map(|_| ())
    }
}

fn profile_tier_level(r: &mut Bits, max_sub_minus1: u32) -> Option<()> {
    r.skip(88)?; // general profile, tier, compatibility, constraint flags
    r.skip(8)?; // general_level_idc
    let (mut profile, mut level) = (Vec::new(), Vec::new());
    for _ in 0..max_sub_minus1 {
        profile.push(r.flag()?);
        level.push(r.flag()?);
    }
    if max_sub_minus1 > 0 {
        for _ in max_sub_minus1..8 {
            r.skip(2)?;
        }
    }
    for i in 0..max_sub_minus1 as usize {
        if profile[i] {
            r.skip(88)?;
        }
        if level[i] {
            r.skip(8)?;
        }
    }
    Some(())
}

fn scaling_list_data(r: &mut Bits) -> Option<()> {
    for size_id in 0..4 {
        let step = if size_id == 3 { 3 } else { 1 };
        let mut matrix_id = 0;
        while matrix_id < 6 {
            if !r.flag()? {
                r.ue()?;
            } else {
                let coefs = 64.min(1u32 << (4 + (size_id << 1)));
                if size_id > 1 {
                    r.se()?;
                }
                for _ in 0..coefs {
                    r.se()?;
                }
            }
            matrix_id += step;
        }
    }
    Some(())
}

/// `st_ref_pic_set(idx)` inside an SPS; returns its `NumDeltaPocs`.
fn st_ref_pic_set(r: &mut Bits, idx: usize, sets: &[u32]) -> Option<u32> {
    let inter = idx != 0 && r.flag()?;
    if inter {
        r.flag()?; // delta_rps_sign
        r.ue()?; // abs_delta_rps_minus1
        let reference = *sets.get(idx - 1)?;
        let mut count = 0;
        for _ in 0..=reference {
            let used = r.flag()?;
            if used || r.flag()? {
                count += 1;
            }
        }
        Some(count)
    } else {
        let neg = r.ue()?;
        let pos = r.ue()?;
        if neg > 16 || pos > 16 {
            return None;
        }
        for _ in 0..neg + pos {
            r.ue()?;
            r.flag()?;
        }
        Some(neg + pos)
    }
}

fn hrd_parameters(r: &mut Bits, max_sub_minus1: u32, sps_id: u32) -> Option<Hrd> {
    let nal = r.flag()?;
    let vcl = r.flag()?;
    let (mut sub_pic, mut initial, mut au) = (false, 0, 0);
    if nal || vcl {
        sub_pic = r.flag()?;
        if sub_pic {
            r.skip(8 + 5 + 1 + 5)?;
        }
        r.skip(8)?; // bit_rate_scale, cpb_size_scale
        if sub_pic {
            r.skip(4)?;
        }
        initial = r.u(5)? + 1;
        au = r.u(5)? + 1;
        r.skip(5)?; // dpb_output_delay_length_minus1
    }
    let mut cpb_cnt = 1;
    for _ in 0..=max_sub_minus1 {
        let general = r.flag()?;
        let within = if general { true } else { r.flag()? };
        let mut low_delay = false;
        if within {
            r.ue()?; // elemental_duration_in_tc_minus1
        } else {
            low_delay = r.flag()?;
        }
        cpb_cnt = if low_delay { 1 } else { r.ue()? + 1 };
        if cpb_cnt > 32 {
            return None;
        }
        // The sub-layer HRD parameters ride on the same flags: bit_rate/cpb_size per cpb.
        for present in [nal, vcl] {
            if present {
                for _ in 0..cpb_cnt {
                    r.ue()?;
                    r.ue()?;
                    if sub_pic {
                        r.ue()?;
                        r.ue()?;
                    }
                    r.flag()?;
                }
            }
        }
    }
    Some(Hrd { sps_id, nal, vcl, sub_pic, cpb_cnt, initial_delay_bits: initial, au_delay_bits: au })
}

/// The HRD an SPS NAL (2-byte header included, emulation prevention still in) declares: `None` when it
/// declares none, or does not parse.
pub fn parse_sps_hrd(sps_nal: &[u8]) -> Option<Hrd> {
    if sps_nal.len() < 4 || (sps_nal[0] >> 1) & 0x3f != 33 {
        return None;
    }
    let rbsp = unescape(&sps_nal[2..]);
    let mut r = Bits { b: &rbsp, p: 0 };
    r.skip(4)?;
    let max_sub_minus1 = r.u(3)?;
    r.skip(1)?;
    profile_tier_level(&mut r, max_sub_minus1)?;
    let sps_id = r.ue()?;
    if r.ue()? == 3 {
        r.skip(1)?;
    }
    r.ue()?;
    r.ue()?;
    if r.flag()? {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    r.ue()?;
    r.ue()?;
    let poc_bits = r.ue()? + 4;
    let ordering_all = r.flag()?;
    for _ in (if ordering_all { 0 } else { max_sub_minus1 })..=max_sub_minus1 {
        r.ue()?;
        r.ue()?;
        r.ue()?;
    }
    for _ in 0..6 {
        r.ue()?;
    }
    if r.flag()? && r.flag()? {
        scaling_list_data(&mut r)?;
    }
    r.skip(2)?; // amp, sao
    if r.flag()? {
        r.skip(8)?;
        r.ue()?;
        r.ue()?;
        r.skip(1)?;
    }
    let sets = r.ue()?;
    if sets > 64 {
        return None;
    }
    let mut num_delta = Vec::new();
    for i in 0..sets as usize {
        let n = st_ref_pic_set(&mut r, i, &num_delta)?;
        num_delta.push(n);
    }
    if r.flag()? {
        let n = r.ue()?;
        for _ in 0..n {
            r.skip(poc_bits)?;
            r.skip(1)?;
        }
    }
    r.skip(2)?; // temporal mvp, strong intra smoothing
    if !r.flag()? {
        return None; // no VUI
    }
    if r.flag()? && r.u(8)? == 255 {
        r.skip(32)?;
    }
    if r.flag()? {
        r.skip(1)?;
    }
    if r.flag()? {
        r.skip(4)?;
        if r.flag()? {
            r.skip(24)?;
        }
    }
    if r.flag()? {
        r.ue()?;
        r.ue()?;
    }
    r.skip(3)?; // neutral chroma, field_seq, frame_field_info_present
    if r.flag()? {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    if !r.flag()? {
        return None; // no timing info, so no HRD
    }
    r.skip(64)?;
    if r.flag()? {
        r.ue()?;
    }
    if !r.flag()? {
        return None; // no HRD parameters
    }
    let hrd = hrd_parameters(&mut r, max_sub_minus1, sps_id)?;
    (hrd.nal || hrd.vcl).then_some(hrd)
}

/// Whether an SEI NAL (prefix or suffix, 2-byte header included) holds a message of `payload_type`.
pub fn sei_has_payload(nal: &[u8], payload_type: usize) -> bool {
    if nal.len() < 3 {
        return false;
    }
    let rbsp = unescape(&nal[2..]);
    let mut p = 0usize;
    while p < rbsp.len() && rbsp[p] != 0x80 {
        let mut field = || {
            let mut v = 0usize;
            while *rbsp.get(p)? == 0xff {
                v += 255;
                p += 1;
            }
            let last = *rbsp.get(p)?;
            p += 1;
            Some(v + last as usize)
        };
        let (Some(t), Some(size)) = (field(), field()) else {
            return false;
        };
        if t == payload_type {
            return true;
        }
        p = p.saturating_add(size);
    }
    false
}

/// A prefix SEI NAL (no start code) with one buffering-period message that agrees with `hrd`, or `None`
/// for an HRD this does not write (sub-picture parameters). The delays are 81000 and 9000 ticks of 90 kHz,
/// the values of a stream that plays, clamped to the field width.
pub fn buffering_period_sei(hrd: &Hrd) -> Option<Vec<u8>> {
    if hrd.sub_pic || hrd.initial_delay_bits > 32 || hrd.au_delay_bits > 32 {
        return None;
    }
    let mut bits: Vec<bool> = Vec::new();
    let mut put = |v: u64, n: u32| (0..n).rev().for_each(|i| bits.push((v >> i) & 1 == 1));
    // bp_seq_parameter_set_id: ue(v)
    let v = u64::from(hrd.sps_id) + 1;
    let len = 64 - v.leading_zeros();
    put(0, len - 1);
    put(v, len);
    put(0, 1); // irap_cpb_params_present_flag
    put(0, 1); // concatenation_flag
    put(0, hrd.au_delay_bits); // au_cpb_removal_delay_delta_minus1
    let max = (1u64 << hrd.initial_delay_bits) - 1;
    for present in [hrd.nal, hrd.vcl] {
        if present {
            for _ in 0..hrd.cpb_cnt {
                put(81_000u64.min(max), hrd.initial_delay_bits);
                put(9_000u64.min(max), hrd.initial_delay_bits);
            }
        }
    }
    put(1, 1); // payload_bit_equal_to_one, then zero bits to the byte
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let payload: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | u8::from(b)))
        .collect();
    let mut rbsp = vec![0u8, payload.len() as u8];
    rbsp.extend_from_slice(&payload);
    rbsp.push(0x80);
    let mut nal = vec![0x4e, 0x01];
    nal.extend_from_slice(&escape(&rbsp));
    Some(nal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// SPS of Tulsa King S4E9 (an NVENC re-encode that crashes the TV): NAL HRD, 24-bit initial delays.
    const E9: &str = "420101022000000300900000030000030096a001e020066\
                      1cbb6599d29084646ffc3016a1220120800001f480002ee03002ef2880001312d00000302faf08200";
    /// SPS of The Agency S1E4 (plays): NAL HRD, 19-bit initial delays, and a buffering period per keyframe.
    const AGENCY: &str = "420101222000000300900000030000030096a001df200641365958a924caa6a1220136c2000007d20000bb80c2492cbc0000bebc200005f5e11000";

    fn nal(s: &str) -> Vec<u8> {
        let mut v = hex(s);
        while v.last() == Some(&0) {
            v.pop();
        }
        v
    }

    #[test]
    fn the_hrd_of_a_failing_nvenc_sps_is_read() {
        let h = parse_sps_hrd(&nal(E9)).expect("E9 declares an HRD");
        assert_eq!((h.sps_id, h.nal, h.vcl, h.sub_pic, h.cpb_cnt), (0, true, false, false, 1));
        assert_eq!((h.initial_delay_bits, h.au_delay_bits), (24, 16));
    }

    #[test]
    fn the_hrd_of_a_working_sps_is_read() {
        let h = parse_sps_hrd(&nal(AGENCY)).expect("The Agency declares an HRD");
        assert_eq!((h.nal, h.vcl, h.sub_pic, h.cpb_cnt), (true, false, false, 1));
        assert_eq!((h.initial_delay_bits, h.au_delay_bits), (19, 12));
    }

    #[test]
    fn a_buffering_period_matches_the_layout_of_the_stream_that_plays() {
        let h = parse_sps_hrd(&nal(AGENCY)).unwrap();
        let sei = buffering_period_sei(&h).unwrap();
        assert_eq!(&sei[..2], &[0x4e, 0x01]);
        // The Agency's own message: type 0, size 7, `80 00 4f 1a 01 19 44` (its delay 81000, offset 9000).
        assert_eq!(&sei[2..], &[0x00, 0x07, 0x80, 0x00, 0x4f, 0x1a, 0x01, 0x19, 0x44, 0x80]);
    }

    #[test]
    fn a_buffering_period_for_the_failing_sps_has_its_24_bit_fields() {
        let sei = buffering_period_sei(&parse_sps_hrd(&nal(E9)).unwrap()).unwrap();
        let rbsp = unescape(&sei[2..]);
        assert_eq!(rbsp[0], 0, "payload type 0");
        assert_eq!(rbsp[1] as usize, rbsp.len() - 3, "size covers the payload, then the trailing 0x80");
        assert_eq!(*rbsp.last().unwrap(), 0x80);
        assert!(sei_has_payload(&sei, 0));
        assert!(!sei_has_payload(&sei, 1));
    }

    #[test]
    fn an_sps_with_no_hrd_or_junk_has_none() {
        assert_eq!(parse_sps_hrd(&[0x42, 0x01, 0x01]), None);
        assert_eq!(parse_sps_hrd(&[0x40, 0x01, 0x0c, 0x01]), None, "a VPS is not an SPS");
    }
}
