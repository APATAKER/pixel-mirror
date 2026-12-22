//! Pure-Rust H.264 Annex-B NAL splitter and SPS dimension/profile parser.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpsInfo {
    pub width: u32,
    pub height: u32,
    pub profile_idc: u8,
    pub constraint_flags: u8,
    pub level_idc: u8,
}

impl SpsInfo {
    pub fn codec_string(&self) -> String {
        format!(
            "avc1.{:02x}{:02x}{:02x}",
            self.profile_idc, self.constraint_flags, self.level_idc
        )
    }
}

/// Splits an Annex-B byte buffer into individual NAL unit slices (without start codes).
pub fn split_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut offsets = Vec::new();
    let mut i = 0;
    while i + 2 < data.len() {
        if i + 3 < data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            offsets.push((i, 4));
            i += 4;
            continue;
        }
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            offsets.push((i, 3));
            i += 3;
            continue;
        }
        i += 1;
    }

    if offsets.is_empty() {
        return if data.is_empty() { vec![] } else { vec![data] };
    }

    let mut nals = Vec::with_capacity(offsets.len());
    for idx in 0..offsets.len() {
        let start = offsets[idx].0 + offsets[idx].1;
        let end = if idx + 1 < offsets.len() {
            offsets[idx + 1].0
        } else {
            data.len()
        };
        if start < end {
            nals.push(&data[start..end]);
        }
    }
    nals
}

pub fn contains_sps(annex_b: &[u8]) -> bool {
    split_annex_b_nals(annex_b)
        .into_iter()
        .any(|nal| !nal.is_empty() && (nal[0] & 0x1F) == 7)
}

pub fn contains_idr(annex_b: &[u8]) -> bool {
    split_annex_b_nals(annex_b)
        .into_iter()
        .any(|nal| !nal.is_empty() && (nal[0] & 0x1F) == 5)
}

pub fn parse_sps_from_annex_b(annex_b: &[u8]) -> Option<SpsInfo> {
    for nal in split_annex_b_nals(annex_b) {
        if !nal.is_empty() && (nal[0] & 0x1F) == 7 {
            if let Some(info) = parse_sps(nal) {
                return Some(info);
            }
        }
    }
    None
}

/// Parses a single H.264 SPS NAL unit (without the Annex-B start code).
pub fn parse_sps(nal: &[u8]) -> Option<SpsInfo> {
    if nal.len() < 4 || (nal[0] & 0x1F) != 7 {
        return None;
    }

    let rbsp = strip_emulation_prevention(&nal[1..]);
    let mut br = BitReader::new(&rbsp);

    let profile_idc = br.read_u8()?;
    let constraint_flags = br.read_u8()?;
    let level_idc = br.read_u8()?;
    let _sps_id = br.read_ue()?;

    let mut chroma_format_idc = 1u32;
    let mut separate_colour_plane_flag = 0u32;

    if matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma_format_idc = br.read_ue()?;
        if chroma_format_idc == 3 {
            separate_colour_plane_flag = br.read_bits(1)?;
        }
        let _bit_depth_luma_minus8 = br.read_ue()?;
        let _bit_depth_chroma_minus8 = br.read_ue()?;
        let _qpprime_y_zero_transform_bypass = br.read_bits(1)?;
        let seq_scaling_matrix_present_flag = br.read_bits(1)?;
        if seq_scaling_matrix_present_flag != 0 {
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            for i in 0..count {
                let present = br.read_bits(1)?;
                if present != 0 {
                    let size = if i < 6 { 16 } else { 64 };
                    skip_scaling_list(&mut br, size)?;
                }
            }
        }
    }

    let _log2_max_frame_num_minus4 = br.read_ue()?;
    let pic_order_cnt_type = br.read_ue()?;
    if pic_order_cnt_type == 0 {
        let _log2_max_pic_order_cnt_lsb_minus4 = br.read_ue()?;
    } else if pic_order_cnt_type == 1 {
        let _delta_pic_order_always_zero_flag = br.read_bits(1)?;
        let _offset_for_non_ref_pic = br.read_se()?;
        let _offset_for_top_to_bottom_field = br.read_se()?;
        let num_ref_frames = br.read_ue()?;
        for _ in 0..num_ref_frames {
            let _ = br.read_se()?;
        }
    }

    let _max_num_ref_frames = br.read_ue()?;
    let _gaps_in_frame_num_value_allowed_flag = br.read_bits(1)?;
    let pic_width_in_mbs_minus1 = br.read_ue()?;
    let pic_height_in_map_units_minus1 = br.read_ue()?;
    let frame_mbs_only_flag = br.read_bits(1)?;
    if frame_mbs_only_flag == 0 {
        let _mb_adaptive_frame_field_flag = br.read_bits(1)?;
    }
    let _direct_8x8_inference_flag = br.read_bits(1)?;
    let frame_cropping_flag = br.read_bits(1)?;

    let (crop_left, crop_right, crop_top, crop_bottom) = if frame_cropping_flag != 0 {
        (br.read_ue()?, br.read_ue()?, br.read_ue()?, br.read_ue()?)
    } else {
        (0, 0, 0, 0)
    };

    let chroma_array_type = if separate_colour_plane_flag == 0 {
        chroma_format_idc
    } else {
        0
    };

    let (crop_unit_x, crop_unit_y) = match chroma_array_type {
        0 => (1, 2 - frame_mbs_only_flag),
        1 => (2, 2 * (2 - frame_mbs_only_flag)),
        2 => (2, 2 - frame_mbs_only_flag),
        3 => (1, 2 - frame_mbs_only_flag),
        _ => (2, 2 * (2 - frame_mbs_only_flag)),
    };

    let raw_width = (pic_width_in_mbs_minus1 + 1).checked_mul(16)?;
    let raw_height = (2 - frame_mbs_only_flag)
        .checked_mul(pic_height_in_map_units_minus1 + 1)?
        .checked_mul(16)?;

    let crop_x = crop_left
        .checked_add(crop_right)?
        .checked_mul(crop_unit_x)?;
    let crop_y = crop_top
        .checked_add(crop_bottom)?
        .checked_mul(crop_unit_y)?;

    let width = raw_width.checked_sub(crop_x)?;
    let height = raw_height.checked_sub(crop_y)?;

    Some(SpsInfo {
        width,
        height,
        profile_idc,
        constraint_flags,
        level_idc,
    })
}

fn strip_emulation_prevention(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if i + 2 < data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 3 {
            out.push(0);
            out.push(0);
            i += 3;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

fn skip_scaling_list(br: &mut BitReader<'_>, size: usize) -> Option<()> {
    let mut last_scale: i32 = 8;
    let mut next_scale: i32 = 8;
    for _ in 0..size {
        if next_scale != 0 {
            let delta = br.read_se()?;
            next_scale = (last_scale + delta + 256) % 256;
        }
        last_scale = if next_scale == 0 {
            last_scale
        } else {
            next_scale
        };
    }
    Some(())
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
        }
    }

    fn read_bit(&mut self) -> Option<u32> {
        if self.byte_pos >= self.data.len() {
            return None;
        }
        let bit = (self.data[self.byte_pos] >> (7 - self.bit_pos)) & 1;
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
        Some(u32::from(bit))
    }

    fn read_bits(&mut self, n: u8) -> Option<u32> {
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | self.read_bit()?;
        }
        Some(val)
    }

    fn read_u8(&mut self) -> Option<u8> {
        self.read_bits(8).map(|v| v as u8)
    }

    fn read_ue(&mut self) -> Option<u32> {
        let mut leading_zeros = 0u8;
        while self.read_bit()? == 0 {
            leading_zeros += 1;
            if leading_zeros > 31 {
                return None;
            }
        }
        if leading_zeros == 0 {
            return Some(0);
        }
        let suffix = self.read_bits(leading_zeros)?;
        Some((1u32 << leading_zeros) - 1 + suffix)
    }

    fn read_se(&mut self) -> Option<i32> {
        let code_num = self.read_ue()?;
        let val = code_num.div_ceil(2) as i32;
        if code_num % 2 == 0 {
            Some(-val)
        } else {
            Some(val)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        bytes: Vec<u8>,
        cur: u8,
        bits: u8,
    }

    impl BitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                cur: 0,
                bits: 0,
            }
        }
        fn push_bit(&mut self, b: u32) {
            self.cur = (self.cur << 1) | ((b & 1) as u8);
            self.bits += 1;
            if self.bits == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.bits = 0;
            }
        }
        fn push_bits(&mut self, v: u32, n: u8) {
            for i in (0..n).rev() {
                self.push_bit((v >> i) & 1);
            }
        }
        fn push_ue(&mut self, v: u32) {
            let code = v + 1;
            let len = 32 - code.leading_zeros();
            for _ in 0..(len - 1) {
                self.push_bit(0);
            }
            self.push_bits(code, len as u8);
        }
        fn finish(mut self) -> Vec<u8> {
            self.push_bit(1);
            if self.bits > 0 {
                self.cur <<= 8 - self.bits;
                self.bytes.push(self.cur);
            }
            self.bytes
        }
    }

    fn build_test_sps(profile: u8, level: u8, width: u32, height: u32) -> Vec<u8> {
        let mb_w = width.div_ceil(16);
        let mb_h = height.div_ceil(16);
        let crop_r = (mb_w * 16 - width) / 2;
        let crop_b = (mb_h * 16 - height) / 2;
        let has_crop = crop_r > 0 || crop_b > 0;

        let mut bw = BitWriter::new();
        bw.push_bits(0x67, 8); // SPS NAL header
        bw.push_bits(u32::from(profile), 8);
        bw.push_bits(0x00, 8); // constraint_flags
        bw.push_bits(u32::from(level), 8);
        bw.push_ue(0); // sps_id
        if profile == 100 {
            bw.push_ue(1); // chroma_format_idc
            bw.push_ue(0); // bit_depth_luma_minus8
            bw.push_ue(0); // bit_depth_chroma_minus8
            bw.push_bit(0); // qpprime_y_zero_transform_bypass
            bw.push_bit(0); // seq_scaling_matrix_present_flag
        }
        bw.push_ue(0); // log2_max_frame_num_minus4
        bw.push_ue(0); // pic_order_cnt_type
        bw.push_ue(0); // log2_max_pic_order_cnt_lsb_minus4
        bw.push_ue(1); // max_num_ref_frames
        bw.push_bit(0); // gaps_in_frame_num
        bw.push_ue(mb_w - 1);
        bw.push_ue(mb_h - 1);
        bw.push_bit(1); // frame_mbs_only_flag
        bw.push_bit(1); // direct_8x8_inference_flag
        bw.push_bit(u32::from(has_crop));
        if has_crop {
            bw.push_ue(0);
            bw.push_ue(crop_r);
            bw.push_ue(0);
            bw.push_ue(crop_b);
        }
        bw.finish()
    }

    #[test]
    fn parses_pixel10_portrait_and_landscape_sps() {
        let sps_portrait = build_test_sps(100, 41, 1080, 2424);
        let sps_landscape = build_test_sps(100, 41, 2424, 1080);

        let mut annex_b = vec![0, 0, 0, 1];
        annex_b.extend_from_slice(&sps_portrait);
        annex_b.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xEE, 0x3C, 0x80]); // PPS

        assert!(contains_sps(&annex_b));
        assert!(!contains_idr(&annex_b));

        let info_p = parse_sps_from_annex_b(&annex_b).unwrap();
        assert_eq!(info_p.width, 1080);
        assert_eq!(info_p.height, 2424);
        assert_eq!(info_p.codec_string(), "avc1.640029");

        let info_l = parse_sps(&sps_landscape).unwrap();
        assert_eq!(info_l.width, 2424);
        assert_eq!(info_l.height, 1080);
    }
}
