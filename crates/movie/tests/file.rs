//! 做出來的檔案：檔頭的內容對得上，聲音用另一套讀檔程式讀得回來。

use movie::{Movie, Part, mix};

const RATE: u32 = 22050;

/// 一塊往右移的方塊。
fn picture(size: [u32; 2], at: u32) -> Vec<u8> {
    let color = |x, y| if (at..at + 16).contains(&x) && (16..32).contains(&y) { [220, 60, 30, 255] } else { [240, 244, 250, 255] };
    (0..size[1]).flat_map(|y| (0..size[0]).flat_map(move |x| color(x, y))).collect()
}

fn made() -> Vec<u8> {
    let size = [160, 90];
    let mut movie = Movie::new(size, 30).unwrap();
    for i in 0..75 {
        movie.push(&picture(size, i)).unwrap();
    }
    assert_eq!((movie.frames(), movie.secs()), (75, 2.5));
    let tone: Vec<f32> = (0..RATE).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5).collect();
    let sound = mix(movie.secs(), RATE, &[Part { at: 1.0, until: 2.0, samples: tone }], None);
    movie.finish(Some((&sound, RATE))).unwrap()
}

/// 依路徑找一格的內容。
fn inside<'a>(mut data: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
    for want in path {
        let mut at = 0;
        data = loop {
            let len = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            if &data[at + 4..at + 8] == *want {
                break &data[at + 8..at + len];
            }
            at += len;
        };
    }
    data
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(data[at * 4..at * 4 + 4].try_into().unwrap())
}

#[test]
fn the_file_describes_its_pictures() {
    let file = made();
    let table: &[&[u8; 4]] = &[b"moov", b"trak", b"mdia", b"minf", b"stbl"];
    let within = |kind: &'static [u8; 4]| inside(&file, &[table, &[kind]].concat());
    let sizes = within(b"stsz");
    assert_eq!(word(sizes, 2), 75);
    assert_eq!((word(within(b"stts"), 2), word(within(b"stts"), 3)), (75, 1000));
    // 一開始與每兩秒可以跳過去
    let keys = within(b"stss");
    assert_eq!((word(keys, 1), word(keys, 2), word(keys, 3)), (2, 1, 61));
    // 第一塊的第一格是完整的一段，第一個位元組的類型是可以開始播的畫面
    let first = word(within(b"stco"), 2) as usize;
    let len = u32::from_be_bytes(file[first..first + 4].try_into().unwrap());
    assert!(len + 4 <= word(sizes, 3) && matches!(file[first + 4] & 31, 5 | 6));
    // 檔頭在內容前面
    let find = |kind: &[u8]| file.windows(4).position(|w| w == kind).unwrap();
    assert!(find(b"moov") < find(b"mdat"));
}

#[test]
fn the_sound_comes_back_on_time() {
    let samples = voice::read(made(), "mp4", 10.0).unwrap();
    let level = |from: f64, to: f64| {
        let part = &samples[(from * f64::from(RATE)) as usize..(to * f64::from(RATE)) as usize];
        (part.iter().map(|v| v * v).sum::<f32>() / part.len() as f32).sqrt()
    };
    // 讀檔程式不一定跳過開頭的 1024 點（0.05 秒），所以兩邊各留一點
    assert!(level(0.1, 0.9) < 0.02 && level(2.2, 2.4) < 0.02);
    assert!((level(1.2, 1.9) - 0.354).abs() < 0.04, "{}", level(1.2, 1.9));
}

#[test]
fn odd_sizes_and_empty_films_are_refused() {
    assert!(Movie::new([161, 90], 30).is_err());
    assert!(Movie::new([160, 90], 30).unwrap().finish(None).is_err());
    let mut movie = Movie::new([160, 90], 30).unwrap();
    assert!(movie.push(&[0; 16]).is_err());
}
