//! Portable clipboard regression tests. Replay any case with its seed.
use crate::{cfhtml, dib, dropfiles, snapshot, urilist};

struct Cases(u32);
impl Cases {
    fn next(&mut self, bound: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % bound
    }
}

// dd83fbe: exhaust every four-sample trace for two generations and an
// unavailable counter, including failures before and after a retry.
#[test]
fn property_only_confirmed_generations_are_returned() {
    for mut trace in 0usize..81 {
        let samples: [_; 4] = std::array::from_fn(|_| {
            let value = [None, Some(u32::MAX), Some(0)][trace % 3];
            trace /= 3;
            value
        });
        let mut counters = samples.into_iter();
        let mut reads = 0usize;
        let actual = snapshot::stable(
            || counters.next().unwrap(),
            || {
                reads += 1;
                reads
            },
        );
        let expected = match samples {
            [Some(a), Some(b), _, _] if a == b => Some((a, 1)),
            [Some(_), Some(_), Some(c), Some(d)] if c == d => Some((c, 2)),
            _ => None,
        };
        assert_eq!(actual, expected, "{samples:?}");
        assert_eq!(
            reads,
            usize::from(samples[0].is_some())
                + usize::from(samples[..3].iter().all(Option::is_some) && samples[0] != samples[1]),
            "{samples:?}"
        );
    }
}

// fbf1b1f, 5e6f19b: file order, repeats, UTF-16 pairs, URI delimiters and
// UTF-8 byte offsets must survive each native format independently.
#[test]
fn property_native_formats_preserve_unicode_and_order() {
    let parts = [
        "a", "é", "文", "😀", "e\u{301}", " ", "%20", "#", "&", "+", "~",
    ];
    for seed in 1..=128 {
        let mut rng = Cases(seed);
        let mut paths = Vec::new();
        for _ in 0..1 + rng.next(12) {
            let name: String = (0..1 + rng.next(40))
                .map(|_| parts[rng.next(parts.len() as u32) as usize])
                .collect();
            paths.push(format!("/tmp/{name}.txt"));
        }
        paths.push(paths[0].clone());
        assert_eq!(
            urilist::parse_uri_list(&urilist::encode_uri_list(&paths)),
            paths,
            "seed {seed}"
        );
        let (action, files) =
            urilist::parse_gnome_copied_files(&urilist::encode_gnome_copied_files(&paths));
        assert_eq!(action, urilist::FileAction::Copy);
        assert_eq!(files, paths, "seed {seed}");
        let mut expected = Vec::new();
        for path in &paths {
            expected.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        expected.extend([0, 0]);
        assert_eq!(
            &dropfiles::encode(&paths)[dropfiles::HEADER_LEN..],
            expected,
            "seed {seed}"
        );

        let fragment = paths.join("\r\n<!--EndFragment-->\n");
        let mut body = cfhtml::build(&fragment);
        body.resize(body.len() + rng.next(32) as usize, 0);
        assert_eq!(cfhtml::parse(&body), Some(fragment), "seed {seed}");
    }
}

// c28a503: a repeated RGB mask block precedes synthesized screenshot
// pixels. A same-sized allocation tail must not shift ordinary pixels.
#[test]
fn property_dib_pixels_survive_repeated_masks_and_padding() {
    for seed in 1..=128 {
        let mut rng = Cases(seed);
        let (w, h) = (1 + rng.next(23), 1 + rng.next(19));
        let mut pixels: Vec<u8> = (0..w * h * 4).map(|_| rng.next(256) as u8).collect();
        // Keep a nonzero alpha in the first stored pixel to distinguish it
        // unambiguously from a red mask and avoid BI_RGB's zero-alpha rule.
        pixels[((h - 1) * w * 4 + 3) as usize] = 255;
        let packed = dib::rgba_to_dib32(w, h, &pixels).unwrap();
        let expected = (w, h, pixels);
        assert_eq!(dib::dib_to_rgba(&packed).unwrap(), expected, "seed {seed}");
        for size in [108u32, 124] {
            let mut header = packed[..40].to_vec();
            header[..4].copy_from_slice(&size.to_le_bytes());
            header[16..20].copy_from_slice(&3u32.to_le_bytes());
            for mask in [0xff0000u32, 0xff00, 0xff, 0xff000000] {
                header.extend(mask.to_le_bytes());
            }
            header.resize(size as usize, 0);
            for repeat in [false, true] {
                let mut data = header.clone();
                if repeat {
                    data.extend_from_slice(&header[40..52]);
                }
                data.extend_from_slice(&packed[40..]);
                if !repeat {
                    data.extend([0; 12]);
                }
                assert_eq!(
                    dib::dib_to_rgba(&data).unwrap(),
                    expected,
                    "seed {seed}, size {size}, repeat {repeat}"
                );
            }
        }
    }
}
