//! Content-defined chunking with FastCDC (Xia et al., USENIX ATC 2016).
//!
//! A fixed-size chunker cuts a file every N bytes, so inserting one byte near
//! the start moves every later boundary and every later chunk looks new.
//! FastCDC instead cuts where a rolling hash of the last 64 bytes hits a
//! pattern, so boundaries follow the content and an insertion only disturbs
//! the chunk it lands in.
//!
//! The three ideas from the paper, all here:
//!
//! * a Gear hash: one shift and one add per byte, with the window size fixed
//!   at 64 bytes by the width of the hash;
//! * skipping the first `min` bytes of every chunk, since no cut may land
//!   there anyway;
//! * normalized chunking: a harder mask before the target size and an easier
//!   one after it, which pulls chunk sizes towards the average.
//!
//! The cut points are bit-for-bit those of the `fastcdc` crate's `v2016`
//! module with the same parameters. A test checks this on random data.

use std::fmt;
use std::io::{self, Read};

/// Gear table: entry `i` is the first 8 bytes, big endian, of MD5 over 64
/// copies of byte `i`. `scripts/gear.py` regenerates it.
#[rustfmt::skip]
const GEAR: [u64; 256] = [
    0x3b5d3c7d207e37dc, 0x784d68ba91123086, 0xcd52880f882e7298, 0xeacf8e4e19fdcca7,
    0xc31f385dfbd1632b, 0x1d5f27001e25abe6, 0x83130bde3c9ad991, 0xc4b225676e9b7649,
    0xaa329b29e08eb499, 0xb67fcbd21e577d58, 0x0027baaada2acf6b, 0xe3ef2d5ac73c2226,
    0x0890f24d6ed312b7, 0xa809e036851d7c7e, 0xf0a6fe5e0013d81b, 0x1d026304452cec14,
    0x03864632648e248f, 0xcdaacf3dcd92b9b4, 0xf5e012e63c187856, 0x8862f9d3821c00b6,
    0xa82f7338750f6f8a, 0x1e583dc6c1cb0b6f, 0x7a3145b69743a7f1, 0xabb20fee404807eb,
    0xb14b3cfe07b83a5d, 0xb9dc27898adb9a0f, 0x3703f5e91baa62be, 0xcf0bb866815f7d98,
    0x3d9867c41ea9dcd3, 0x1be1fa65442bf22c, 0x14300da4c55631d9, 0xe698e9cbc6545c99,
    0x4763107ec64e92a5, 0xc65821fc65696a24, 0x76196c064822f0b7, 0x485be841f3525e01,
    0xf652bc9c85974ff5, 0xcad8352face9e3e9, 0x2a6ed1dceb35e98e, 0xc6f483badc11680f,
    0x3cfd8c17e9cf12f1, 0x89b83c5e2ea56471, 0xae665cfd24e392a9, 0xec33c4e504cb8915,
    0x3fb9b15fc9fe7451, 0xd7fd1fd1945f2195, 0x31ade0853443efd8, 0x255efc9863e1e2d2,
    0x10eab6008d5642cf, 0x46f04863257ac804, 0xa52dc42a789a27d3, 0xdaaadf9ce77af565,
    0x6b479cd53d87febb, 0x6309e2d3f93db72f, 0xc5738ffbaa1ff9d6, 0x6bd57f3f25af7968,
    0x67605486d90d0a4a, 0xe14d0b9663bfbdae, 0xb7bbd8d816eb0414, 0xdef8a4f16b35a116,
    0xe7932d85aaaffed6, 0x08161cbae90cfd48, 0x855507beb294f08b, 0x91234ea6ffd399b2,
    0xad70cf4b2435f302, 0xd289a97565bc2d27, 0x8e558437ffca99de, 0x96d2704b7115c040,
    0x0889bbcdfc660e41, 0x5e0d4e67dc92128d, 0x72a9f8917063ed97, 0x438b69d409e016e3,
    0xdf4fed8a5d8a4397, 0x00f41dcf41d403f7, 0x4814eb038e52603f, 0x9dafbacc58e2d651,
    0xfe2f458e4be170af, 0x4457ec414df6a940, 0x06e62f1451123314, 0xbd1014d173ba92cc,
    0xdef318e25ed57760, 0x9fea0de9dfca8525, 0x459de1e76c20624b, 0xaeec189617e2d666,
    0x126a2c06ab5a83cb, 0xb1321532360f6132, 0x65421503dbb40123, 0x2d67c287ea089ab3,
    0x6c93bff5a56bd6b6, 0x4ffb2036cab6d98d, 0xce7b785b1be7ad4f, 0xedb42ef6189fd163,
    0xdc905288703988f6, 0x365f9c1d2c691884, 0xc640583680d99bfe, 0x3cd4624c07593ec6,
    0x7f1ea8d85d7c5805, 0x014842d480b57149, 0x0b649bcb5a828688, 0xbcd5708ed79b18f0,
    0xe987c862fbd2f2f0, 0x982731671f0cd82c, 0xbaf13e8b16d8c063, 0x8ea3109cbd951bba,
    0xd141045bfb385cad, 0x2acbc1a0af1f7d30, 0xe6444d89df03bfdf, 0xa18cc771b8188ff9,
    0x9834429db01c39bb, 0x214add07fe086a1f, 0x8f07c19b1f6b3ff9, 0x56a297b1bf4ffe55,
    0x94d558e493c54fc7, 0x40bfc24c764552cb, 0x931a706f8a8520cb, 0x32229d322935bd52,
    0x2560d0f5dc4fefaf, 0x9dbcc48355969bb6, 0x0fd81c3985c0b56a, 0xe03817e1560f2bda,
    0xc1bb4f81d892b2d5, 0xb0c4864f4e28d2d7, 0x3ecc49f9d9d6c263, 0x51307e99b52ba65e,
    0x8af2b688da84a752, 0xf5d72523b91b20b6, 0x6d95ff1ff4634806, 0x562f21555458339a,
    0xc0ce47f889336346, 0x487823e5089b40d8, 0xe4727c7ebc6d9592, 0x5a8f7277e94970ba,
    0xfca2f406b1c8bb50, 0x5b1f8a95f1791070, 0xd304af9fc9028605, 0x5440ab7fc930e748,
    0x312d25fbca2ab5a1, 0x10f4a4b234a4d575, 0x90301d55047e7473, 0x3b6372886c61591e,
    0x293402b77c444e06, 0x451f34a4d3e97dd7, 0x3158d814d81bc57b, 0x034942425b9bda69,
    0xe2032ff9e532d9bb, 0x62ae066b8b2179e5, 0x9545e10c2f8d71d8, 0x7ff7483eb2d23fc0,
    0x00945fcebdc98d86, 0x8764bbbe99b26ca2, 0x1b1ec62284c0bfc3, 0x58e0fcc4f0aa362b,
    0x5f4abefa878d458d, 0xfd74ac2f9607c519, 0xa4e3fb37df8cbfa9, 0xbf697e43cac574e5,
    0x86f14a3f68f4cd53, 0x24a23d076f1ce522, 0xe725cd8048868cc8, 0xbf3c729eb2464362,
    0xd8f6cd57b3cc1ed8, 0x6329e52425541577, 0x62aa688ad5ae1ac0, 0x0a242566269bf845,
    0x168b1a4753aca74b, 0xf789afefff2e7e3c, 0x6c3362093b6fccdb, 0x4ce8f50bd28c09b2,
    0x006a2db95ae8aa93, 0x975b0d623c3d1a8c, 0x18605d3935338c5b, 0x5bb6f6136cad3c71,
    0x0f53a20701f8d8a6, 0xab8c5ad2e7e93c67, 0x40b5ac5127acaa29, 0x8c7bf63c2075895f,
    0x78bd9f7e014a805c, 0xb2c9e9f4f9c8c032, 0xefd6049827eb91f3, 0x2be459f482c16fbd,
    0xd92ce0c5745aaa8c, 0x0aaa8fb298d965b9, 0x2b37f92c6c803b15, 0x8c54a5e94e0f0e78,
    0x95f9b6e90c0a3032, 0xe7939faa436c7874, 0xd16bfe8f6a8a40c9, 0x44982b86263fd2fa,
    0xe285fb39f984e583, 0x779a8df72d7619d3, 0xf2d79a8de8d5dd1e, 0xd1037354d66684e2,
    0x004c82a4e668a8e5, 0x31d40a7668b044e6, 0xd70578538bd02c11, 0xdb45431078c5f482,
    0x977121bb7f6a51ad, 0x73d5ccbd34eff8dd, 0xe437a07d356e17cd, 0x47b2782043c95627,
    0x9fb251413e41d49a, 0xccd70b60652513d3, 0x1c95b31e8a1b49b2, 0xcae73dfd1bcb4c1b,
    0x34d98331b1f5b70f, 0x784e39f22338d92f, 0x18613d4a064df420, 0xf1d8dae25f0bcebe,
    0x33f77c15ae855efc, 0x3c88b3b912eb109c, 0x956a2ec96bafeea5, 0x1aa005b5e0ad0e87,
    0x5500d70527c4bb8e, 0xe36c57196421cc44, 0x13c4d286cc36ee39, 0x5654a23d818b2a81,
    0x77b1dc13d161abdc, 0x734f44de5f8d5eb5, 0x60717e174a6c89a2, 0xd47d9649266a211e,
    0x5b13a4322bb69e90, 0xf7669609f8b5fc3c, 0x21e6ac55bedcdac9, 0x9b56b62b61166dea,
    0xf48f66b939797e9c, 0x35f332f9c0e6ae9a, 0xcc733f6a9a878db0, 0x3da161e41cc108c2,
    0xb7d74ae535914d51, 0x4d493b0b11d36469, 0xce264d1dfba9741a, 0xa9d1f2dc7436dc06,
    0x70738016604c2a27, 0x231d36e96e93f3d5, 0x7666881197838d19, 0x4a2a83090aaad40c,
    0xf1e761591668b35d, 0x7363236497f730a7, 0x301080e37379dd4d, 0x502dea2971827042,
    0xc2c5eb858f32625f, 0x786afb9edfafbdff, 0xdaee0d868490b2a4, 0x617366b3268609f6,
    0xae0e35a0fe46173e, 0xd1a07de93e824f11, 0x079b8b115ea4cca8, 0x93a99274558faebb,
    0xfb1e6e22e08a03b3, 0xea635fdba3698dd0, 0xcf53659328503a5c, 0xcde3b31e6fd5d780,
    0x8e3e4221d3614413, 0xef14d0d86bf1a22c, 0xe1d830d3f16c5ddb, 0xaabd2b2a451504e1,
];

/// Masks by log2 of the target chunk size. The 8 KiB entry is the one given
/// in the FastCDC paper; the others are the spread-bit masks published with
/// fastcdc-rs (see THIRD_PARTY.md). A mask with `k` one bits matches a random
/// hash with probability 2^-k.
#[rustfmt::skip]
const MASKS: [u64; 26] = [
    0, 0, 0, 0, 0,
    0x0000_0000_0180_4110, // used only by level 3 normalization at 256 B
    0x0000_0000_0180_3110, // 64 B
    0x0000_0000_1803_5100, // 128 B
    0x0000_0018_0003_5300, // 256 B
    0x0000_0190_0035_3000, // 512 B
    0x0000_5900_0353_0000, // 1 KiB
    0x0000_d900_0353_0000, // 2 KiB
    0x0000_d901_0353_0000, // 4 KiB
    0x0000_d903_0353_0000, // 8 KiB
    0x0000_d903_1353_0000, // 16 KiB
    0x0000_d90f_0353_0000, // 32 KiB
    0x0000_d903_0353_7000, // 64 KiB
    0x0000_d907_0353_7000, // 128 KiB
    0x0000_d907_0753_7000, // 256 KiB
    0x0000_d917_0753_7000, // 512 KiB
    0x0000_d917_4753_7000, // 1 MiB
    0x0000_d917_6753_7000, // 2 MiB
    0x0000_d937_6753_7000, // 4 MiB
    0x0000_d937_7753_7000, // 8 MiB
    0x0000_d937_7757_7000, // 16 MiB
    0x0000_db37_7757_7000, // used only by level 3 normalization at 4 MiB
];

/// Chunking parameters. Two snapshots can only be compared if they were taken
/// with the same parameters, so they are stored in every snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// No chunk is shorter than this, except the last one of a file.
    pub min: u32,
    /// Target average chunk size. Must be a power of two.
    pub avg: u32,
    /// No chunk is longer than this.
    pub max: u32,
    /// Normalization level, 0 to 3. Higher levels pull chunk sizes closer
    /// to `avg` at a small cost in how well boundaries survive edits.
    pub level: u8,
}

impl Default for Params {
    /// 16 KiB / 64 KiB / 256 KiB, level 1. See docs/adr/0001.
    fn default() -> Self {
        Params {
            min: 16 * 1024,
            avg: 64 * 1024,
            max: 256 * 1024,
            level: 1,
        }
    }
}

/// Why a set of chunking parameters was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadParams(String);

impl fmt::Display for BadParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadParams {}

impl Params {
    /// Parameters for a target average size, with `min = avg / 4` and
    /// `max = avg * 4`, the ratios the FastCDC paper evaluates.
    pub fn with_avg(avg: u32) -> Result<Params, BadParams> {
        Params {
            min: avg / 4,
            avg,
            max: avg.saturating_mul(4),
            level: 1,
        }
        .validate()
    }

    /// Check the parameters against the ranges the mask table covers.
    pub fn validate(self) -> Result<Params, BadParams> {
        let Params { min, avg, max, level } = self;
        if !avg.is_power_of_two() || !(256..=4 << 20).contains(&avg) {
            return Err(BadParams(format!(
                "average chunk size {avg} must be a power of two from 256 B to 4 MiB"
            )));
        }
        if !(64..=avg).contains(&min) {
            return Err(BadParams(format!(
                "minimum chunk size {min} must be from 64 B to the average {avg}"
            )));
        }
        if !(avg..=16 << 20).contains(&max) {
            return Err(BadParams(format!(
                "maximum chunk size {max} must be from the average {avg} to 16 MiB"
            )));
        }
        if level > 3 {
            return Err(BadParams(format!("normalization level {level} must be 0 to 3")));
        }
        Ok(self)
    }

    fn masks(self) -> (u64, u64) {
        let bits = self.avg.trailing_zeros() as usize;
        let level = usize::from(self.level);
        (MASKS[bits + level], MASKS[bits - level])
    }
}

/// A chunker ready to cut. Building one looks up the masks once.
#[derive(Clone, Copy, Debug)]
pub struct Chunker {
    params: Params,
    mask_s: u64,
    mask_l: u64,
}

impl Chunker {
    /// Build a chunker. The parameters are validated first.
    pub fn new(params: Params) -> Result<Chunker, BadParams> {
        let params = params.validate()?;
        let (mask_s, mask_l) = params.masks();
        Ok(Chunker { params, mask_s, mask_l })
    }

    /// The parameters this chunker was built with.
    pub fn params(&self) -> Params {
        self.params
    }

    /// Length of the first chunk of `data`, treating `data` as everything
    /// that is left of the input. Returns 0 only for empty input.
    ///
    /// Only the first `max` bytes are looked at, which is what lets
    /// [`Chunker::read`] work on a bounded buffer.
    pub fn cut(&self, data: &[u8]) -> usize {
        let min = self.params.min as usize;
        let avg = self.params.avg as usize;
        let max = self.params.max as usize;
        if data.len() <= min {
            return data.len();
        }
        let end = data.len().min(max);
        let center = avg.min(end);
        let mut hash: u64 = 0;
        let mut i = min;
        // Before the target size: the mask with more one bits, so cuts are rare.
        while i < center {
            hash = (hash << 1).wrapping_add(GEAR[usize::from(data[i])]);
            if hash & self.mask_s == 0 {
                return i;
            }
            i += 1;
        }
        // After it: the mask with fewer one bits, so a cut comes soon.
        while i < end {
            hash = (hash << 1).wrapping_add(GEAR[usize::from(data[i])]);
            if hash & self.mask_l == 0 {
                return i;
            }
            i += 1;
        }
        end
    }

    /// Split an in-memory buffer into chunks.
    pub fn chunks<'a>(&self, data: &'a [u8]) -> Chunks<'a> {
        Chunks {
            chunker: *self,
            rest: data,
        }
    }

    /// Chunk everything `reader` produces, calling `each` with every chunk in
    /// order. Memory use is bounded by a buffer of a few times `max`, so this
    /// works on files of any size. Returns the number of bytes read.
    pub fn read<R: Read>(&self, mut reader: R, mut each: impl FnMut(&[u8])) -> io::Result<u64> {
        let max = self.params.max as usize;
        let mut buf = vec![0u8; (4 * max).max(1 << 20)];
        let (mut start, mut end) = (0usize, 0usize);
        let mut eof = false;
        let mut total = 0u64;
        loop {
            // A cut looks at most `max` bytes ahead, so until the input ends
            // the buffer must hold at least that many unchunked bytes.
            while !eof && end - start < max {
                if buf.len() - end < max {
                    buf.copy_within(start..end, 0);
                    end -= start;
                    start = 0;
                }
                match reader.read(&mut buf[end..]) {
                    Ok(0) => eof = true,
                    Ok(n) => {
                        end += n;
                        total += n as u64;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            if start == end {
                return Ok(total);
            }
            let n = self.cut(&buf[start..end]);
            each(&buf[start..start + n]);
            start += n;
        }
    }
}

/// Iterator over the chunks of an in-memory buffer, from [`Chunker::chunks`].
#[derive(Clone, Debug)]
pub struct Chunks<'a> {
    chunker: Chunker,
    rest: &'a [u8],
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let n = self.chunker.cut(self.rest);
        let (chunk, rest) = self.rest.split_at(n);
        self.rest = rest;
        Some(chunk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize, mut seed: u64) -> Vec<u8> {
        // splitmix64; good enough to make test data look random.
        (0..len)
            .map(|_| {
                seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = seed;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                (z ^ (z >> 31)) as u8
            })
            .collect()
    }

    #[test]
    fn parameter_checks() {
        assert!(Params::with_avg(65536).is_ok());
        assert!(Params::with_avg(65535).is_err());
        assert!(Params::with_avg(128).is_err());
        assert!(
            Params {
                level: 4,
                ..Params::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Params {
                min: 70_000,
                ..Params::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Params {
                max: 1000,
                ..Params::default()
            }
            .validate()
            .is_err()
        );
        assert_eq!(Params::with_avg(65536), Ok(Params::default()));
    }

    #[test]
    fn chunks_cover_the_input_and_respect_the_bounds() {
        let data = noise(3 << 20, 1);
        let c = Chunker::new(Params::with_avg(8192).unwrap()).unwrap();
        let chunks: Vec<&[u8]> = c.chunks(&data).collect();
        assert_eq!(chunks.concat(), data);
        let (last, body) = chunks.split_last().unwrap();
        assert!(body.iter().all(|ch| (2048..=32768).contains(&ch.len())));
        assert!(last.len() <= 32768);
        let mean = data.len() / chunks.len();
        assert!((6000..12000).contains(&mean), "mean chunk {mean}");
    }

    #[test]
    fn zeros_fall_back_to_max_sized_chunks() {
        let data = vec![0u8; 1 << 20];
        let c = Chunker::new(Params::with_avg(4096).unwrap()).unwrap();
        assert!(c.chunks(&data).all(|ch| ch.len() == 16384));
    }

    #[test]
    fn streaming_matches_in_memory() {
        let data = noise(5_000_003, 2);
        let c = Chunker::new(Params::with_avg(65536).unwrap()).unwrap();
        let expected: Vec<usize> = c.chunks(&data).map(<[u8]>::len).collect();
        // A reader that returns odd-sized short reads.
        struct Dribble<'a>(&'a [u8], usize);
        impl Read for Dribble<'_> {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.1 = (self.1 * 7 + 3) % 70_001;
                let n = self.1.min(out.len()).min(self.0.len());
                out[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let mut got = Vec::new();
        let total = c.read(Dribble(&data, 1), |ch| got.push(ch.len())).unwrap();
        assert_eq!(total, data.len() as u64);
        assert_eq!(got, expected);
    }

    #[test]
    fn an_insertion_disturbs_only_nearby_chunks() {
        let data = noise(2 << 20, 3);
        let mut edited = data.clone();
        edited.insert(100_000, b'!');
        let c = Chunker::new(Params::with_avg(8192).unwrap()).unwrap();
        let before: std::collections::HashSet<&[u8]> = c.chunks(&data).collect();
        let after: Vec<&[u8]> = c.chunks(&edited).collect();
        let changed = after.iter().filter(|ch| !before.contains(*ch)).count();
        assert!(changed <= 2, "{changed} of {} chunks changed", after.len());
    }

    #[test]
    fn same_cut_points_as_the_fastcdc_crate() {
        use fastcdc::v2016::{FastCDC, Normalization};
        let levels = [
            Normalization::Level0,
            Normalization::Level1,
            Normalization::Level2,
            Normalization::Level3,
        ];
        for (seed, avg) in [(10, 256u32), (11, 1024), (12, 8192), (13, 65536), (14, 1 << 20)] {
            let data = noise(6 << 20, seed);
            for (level, norm) in levels.into_iter().enumerate() {
                let params = Params {
                    level: level as u8,
                    ..Params::with_avg(avg).unwrap()
                };
                let ours: Vec<usize> = Chunker::new(params).unwrap().chunks(&data).map(<[u8]>::len).collect();
                let theirs: Vec<usize> = FastCDC::with_level(&data, params.min, avg, params.max, norm)
                    .map(|ch| ch.length)
                    .collect();
                assert_eq!(ours, theirs, "avg {avg}, level {level}");
            }
        }
    }
}
