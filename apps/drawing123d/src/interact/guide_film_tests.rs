use super::*;
use viewport_gpu::CapturedImage;

const WANT: FilmWant = FilmWant { lang: ViewerLang::ZhTw, tall: false, short: 72 };

impl Film {
    /// 當作 3D 畫面回傳了這一格。
    pub(crate) fn answer(&self, shade: u8) {
        if let Wait::Picture(sink, _) = &self.wait {
            let [width, height] = self.want.size();
            let rgba = vec![shade; (width * height * 4) as usize];
            *sink.lock().unwrap() = Some(Ok(CapturedImage { width, height, rgba }));
        }
    }

    /// 每段旁白的開始與結束。
    pub(crate) fn told(&self) -> Vec<(f64, f64)> {
        self.said.iter().map(|s| (s.at, s.until)).collect()
    }

    pub(crate) fn frames(&self) -> usize {
        self.movie.frames()
    }
}

fn film() -> Film {
    Film::new(WANT, "片.mp4".into(), 5.0, 1.0).unwrap()
}

#[test]
fn sizes_are_even_and_follow_the_shape() {
    let size = |tall, short| FilmWant { tall, short, ..WANT }.size();
    assert_eq!((size(false, 720), size(true, 720)), ([1280, 720], [720, 1280]));
    assert_eq!((size(false, 1080), size(true, 1080)), ([1920, 1080], [1080, 1920]));
    assert!((film().stage().y - SHORT).abs() < 0.01);
}

#[test]
fn time_moves_only_when_a_picture_arrives() {
    let mut film = film();
    assert_eq!((film.advance(), film.settling()), (0.0, true));
    let voice = |sound: &str, turn| Some((sound.to_owned(), turn));
    for (i, voice) in [None, voice("a", 1), voice("a", 1), voice("a", 2), None].into_iter().enumerate() {
        film.shoot(Look { text: "字幕".into(), ..Default::default() }, voice);
        assert_eq!(film.advance(), 0.0, "還沒收到");
        assert!(film.waiting() && film.develop() == Ok(()) && film.frames() == i);
        film.answer(100);
        assert_eq!(film.advance(), 1.0 / 30.0);
        assert!(film.develop() == Ok(()) && !film.waiting() && film.frames() == i + 1);
    }
    let near = |a: f64, b: f64| (a * 30.0 - b).abs() < 1e-6;
    let told = film.told();
    assert!(told.len() == 2 && near(told[0].0, 1.0) && near(told[0].1, 3.0) && near(told[1].0, 3.0) && near(told[1].1, 4.0), "{told:?}");
    assert!((film.clock - 5.0 - 5.0 / 30.0).abs() < 1e-9);
}

#[test]
fn a_view_that_never_answers_gives_up() {
    let mut film = film();
    film.shoot(Look::default(), None);
    let mut last = Ok(());
    for _ in 0..=WAIT_LIMIT {
        assert_eq!(last, Ok(()));
        film.advance();
        last = film.develop();
    }
    assert_eq!(last, Err(FilmError::Silent));
}
