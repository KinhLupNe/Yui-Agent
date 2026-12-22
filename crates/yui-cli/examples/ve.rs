//! Yui's drawing, judged by eye without a window: boards rendered to PNG.
//!
//! ```text
//! cargo run --release -p yui-cli --example ve -- but
//! cargo run --release -p yui-cli --example ve -- anh A.yuiboard B.yuiboard ... OUT.png
//! ```
//!
//! `but` is the sheet of brushes; `anh` puts saved answers side by side.
//! Neither asks a model. These do, a few times each, and keep the answer:
//!
//! ```text
//! ve truoc "con gà" docs/ve/mau/ga-truoc.txt      the way it was before
//! ve sau "con gà" docs/ve/mau/ga.txt [model]      the painter, with its second look
//! ```

use yui_brain::gemini::{Gemini, Request};
use yui_brain::painter::{self, Pen, Wish};
use yui_brain::studio::{FromStudio, Studio};
use yui_core::art::Canvas;
use yui_core::board::{self, Board, BoardSurface, Fit};
use yui_core::pic::Path;
use yui_core::pic::proof::proof;
use yui_core::ruler::Ruler;
use yui_core::tidy;

const W: usize = 1000;
const H: usize = 625;

#[cfg(windows)]
fn letters(t: &str, px: f64, bold: bool) -> yui_core::draw::Mask {
    yui_win::overlay::text_mask(t, px, bold)
}

#[cfg(not(windows))]
fn letters(_: &str, _: f64, _: bool) -> yui_core::draw::Mask {
    yui_core::draw::Mask::default()
}

/// The board at twice the size, brought down: what a sharp screen shows.
fn picture(b: &Board, w: usize, h: usize) -> Vec<u8> {
    let mut c = Canvas::new(w, h);
    let mut s = BoardSurface {
        fit: Fit::new(w, h),
        scale: w as f64 / 1200.0,
        text: letters,
    };
    b.render(&mut c, &mut s);
    c.px.iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect()
}

fn png(path: &str, w: usize, h: usize, rgb: &[u8]) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_compression(png::Compression::High);
    e.write_header()
        .and_then(|mut w| w.write_image_data(rgb))
        .map_err(|e| format!("{path}: {e}"))
}

/// Boards in a grid, a thin gap between them.
fn sheet(boards: &[Board], across: usize, out: &str) -> Result<(), String> {
    let gap = 12;
    let down = boards.len().div_ceil(across);
    let (sw, sh) = (across * W + (across + 1) * gap, down * H + (down + 1) * gap);
    let mut all = vec![235u8; sw * sh * 3];
    for (n, b) in boards.iter().enumerate() {
        let rgb = picture(b, W, H);
        let (x, y) = (gap + (n % across) * (W + gap), gap + (n / across) * (H + gap));
        for row in 0..H {
            let to = ((y + row) * sw + x) * 3;
            all[to..to + W * 3].copy_from_slice(&rgb[row * W * 3..(row + 1) * W * 3]);
        }
    }
    png(out, sw, sh, &all)
}

fn brushes() -> Result<Board, String> {
    let mut b = Board::new();
    b.apply("paper #FBF6EA")?;
    for (i, brush) in ["ink", "pencil", "marker", "brush"].iter().enumerate() {
        let y = 130 + i as i32 * 170;
        for (j, w) in [3, 7, 16].iter().enumerate() {
            let x = 60 + j as i32 * 330;
            b.apply(&format!(
                "path \"{brush} {w}\" \"M {x} {y} c 60 -110 110 90 150 -10 s 90 -90 130 20\" ink #2B2440 {w} brush {brush}"
            ))?;
        }
        let x = 1100;
        b.apply(&format!(
            "path \"{brush} tròn\" \"M {x} {y} a 60 60 0 1 1 120 0 a 60 60 0 1 1 -120 0 Z\" ink #2B2440 7 brush {brush}"
        ))?;
        b.apply(&format!(
            "path \"{brush} góc\" \"M {} {} l 60 -100 l 60 100 l 60 -100 l 40 100\" ink #2B2440 7 brush {brush}",
            x + 170,
            y + 40
        ))?;
    }
    for (i, f) in [
        "fill #F2B84B",
        "fill #F2B84B #D9603B 90",
        "wash #6FA8DC",
        "wash #F2B84B #D9603B 60",
    ]
    .iter()
    .enumerate()
    {
        let x = 90 + i * 370;
        b.apply(&format!(
            "path \"mảng {i}\" \"M {x} 860 c 10 -90 200 -110 250 -20 s -20 110 -120 100 s -140 -10 -130 -80 Z\" {f} ink #3A2A1E 5"
        ))?;
    }
    Ok(b)
}

/// A line of a model on the paper's own ruler, put on the board.
fn lay(b: &mut Board, l: &str) -> Result<(), String> {
    for l in painter::expand(l)? {
        b.apply(&Ruler::Paper.line(&tidy::tidy(&l)?, true)?)?;
    }
    Ok(())
}

/// What a ruler sees: mended where Yui can, told where it cannot.
fn mend(b: &mut Board) -> Vec<String> {
    for _ in 0..3 {
        let p = proof(&b.parts());
        if p.mend.is_empty() {
            return p.faults;
        }
        for l in &p.mend {
            println!("  Yui tự sửa: {}", l.chars().take(70).collect::<String>());
            let _ = b.apply(l);
        }
    }
    proof(&b.parts()).faults
}

/// A kept answer (paper numbers, comments left out) drawn again. A line
/// `=== ...` starts the next look.
fn load(path: &str, looks: usize) -> Result<Board, String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let (mut b, mut bad, mut n) = (Board::new(), 0, 0);
    for l in t
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
    {
        if l.starts_with("===") {
            mend(&mut b);
            n += 1;
            if n > looks {
                break;
            }
        } else if let Err(e) = lay(&mut b, l) {
            bad += 1;
            println!("  {e}: {}", l.chars().take(90).collect::<String>());
        }
    }
    for f in mend(&mut b) {
        println!("  còn: {f}");
    }
    println!("{path}: {} hình, {bad} dòng hỏng", b.len());
    Ok(b)
}

/// A kept answer as the person sees it come: a picture of the sheet now and
/// then, and how long one frame takes.
/// Notes on a made-up window with a crowded tool bar: as they come, and done.
fn notes(out: &str) -> Result<(), String> {
    use yui_core::art::Rgba;
    use yui_core::draw::{self, Shape};
    use yui_core::note::Area;
    let (w, h) = (1280usize, 720usize);
    let grey = |v: u8| Rgba::rgb(v, v, v, 1.0);
    let mut window = Canvas::new(w, h);
    window.round_rect(0.0, 0.0, w as f64, h as f64, 0.0, grey(250));
    window.round_rect(0.0, 0.0, w as f64, 128.0, 0.0, grey(232));
    let mut things: Vec<Area> = Vec::new();
    for j in 0..2 {
        for i in 0..14 {
            things.push(Area::new(24.0 + i as f64 * 88.0, 36.0 + j as f64 * 44.0, 78.0, 34.0));
        }
    }
    for i in 0..6 {
        things.push(Area::new(24.0, 160.0 + i as f64 * 44.0, 180.0, 34.0));
    }
    things.push(Area::new(1140.0, 660.0, 110.0, 38.0));
    for t in &things {
        window.round_rect(t.x, t.y, t.w, t.h, 6.0, grey(205));
    }
    let mut s = BoardSurface {
        fit: Fit {
            k: 1.0,
            ox: 0.0,
            oy: 0.0,
        },
        scale: 1.0,
        text: letters,
    };
    let mut marks: Vec<Shape> = Vec::new();
    for (i, t) in [
        (19, "Bấm vào đây để lưu bài, rồi chọn chỗ lưu là Màn hình"),
        (30, "Mở mục này trước"),
        (34, "Xong thì bấm Gửi"),
    ] {
        let a = things[i];
        let line = format!("note {} {} {} {} \"{t}\"", a.x, a.y, a.w, a.h);
        let yui_core::command::Command::Draw(n) = yui_core::command::parse_line(&line)? else {
            continue;
        };
        let mut busy = things.clone();
        busy.extend(marks.iter().filter_map(|m| match m {
            Shape::Note { lay, .. } => lay.map(|l| l.words),
            _ => None,
        }));
        let t0 = std::time::Instant::now();
        marks.push(draw::settled(n, &mut s, &busy, (w as f64, h as f64)));
        println!("chọn chỗ: {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    let mut all = Vec::new();
    for ms in [450.0, 1350.0, f64::MAX] {
        let mut c = Canvas::new(w, h);
        c.px.copy_from_slice(&window.px);
        for m in &marks {
            draw::render_shape_at(&mut c, &mut s, m, 1.0, ms);
        }
        all.extend(c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    }
    png(out, w, 3 * h, &all)
}

fn film(path: &str, dir: &str) -> Result<(), String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut b = Board::new();
    for l in t.lines().map(str::trim).take_while(|l| !l.starts_with("===")) {
        for l in painter::expand(l).unwrap_or_default() {
            if painter::allowed(&l) {
                b.draw_shown(&Ruler::Paper.line(&l, true)?)?;
            }
        }
    }
    let (w, h) = (1200, 750);
    let (mut now, mut n, mut cost): (f64, usize, Vec<f64>) = (0.0, 0, Vec::new());
    while b.showing() {
        let mut c = Canvas::new(w, h);
        let mut s = BoardSurface {
            fit: Fit::new(w, h),
            scale: 1.0,
            text: letters,
        };
        let t0 = std::time::Instant::now();
        b.render_at(&mut c, &mut s, now);
        cost.push(t0.elapsed().as_secs_f64() * 1000.0);
        if n % 25 == 6 {
            let rgb: Vec<u8> =
                c.px.iter()
                    .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
                    .collect();
            png(&format!("{dir}/{:05.0}.png", now), w, h, &rgb)?;
        }
        now += 50.0;
        n += 1;
    }
    cost.sort_by(f64::total_cmp);
    println!(
        "{path}: vẽ trong {:.1} s, {n} khung; mỗi khung {:.0} ms (giữa), {:.0} ms (p95), {:.0} ms (lâu nhất)",
        now / 1000.0,
        cost[n / 2],
        cost[n * 95 / 100],
        cost[n - 1]
    );
    Ok(())
}

/// The whole way as Yui goes it: sketch, race of models, second look; when
/// each thing came. The board (its own units) is kept in OUT.
fn real(what: &str, out: &str) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let t0 = std::time::Instant::now();
    let look = |b: &Board| {
        let data = picture(b, 1200, 750);
        yui_core::frame::jpeg(
            &yui_core::frame::Rgb {
                width: 1200,
                height: 750,
                data,
            },
            88,
        )
        .ok()
    };
    let _studio = Studio::begin(what.to_string(), Vec::new(), Box::new(look), tx);
    let mut b = Board::new();
    let (mut n, mut last) = (0, 0.0);
    for m in rx {
        let s = t0.elapsed().as_secs_f64();
        match m {
            FromStudio::Line(l) => {
                n += 1;
                if n == 1 || s - last > 2.0 {
                    println!("{s:5.1} s  dòng {n}: {}", l.chars().take(70).collect::<String>());
                }
                last = s;
                if let Err(e) = b.apply(&l) {
                    println!("  {e}");
                }
            }
            FromStudio::Status(t) => println!("{s:5.1} s  [{t}]"),
            FromStudio::Done { ok, text } => {
                println!("{s:5.1} s  xong ({ok}): {text}");
                break;
            }
        }
    }
    std::fs::write(out, b.to_text()).map_err(|e| e.to_string())?;
    png(&format!("{out}.png"), W, H, &picture(&b, W, H))
}

/// How it was: the lines the talking model wrote for the board by itself.
fn before(what: &str, out: &str) -> Result<(), String> {
    let g = Gemini::from_env()?;
    let r = Request {
        system: format!(
            "{}\n\nThe board is open and empty. Answer ONLY with the lines you would pass to board draw.",
            yui_brain::realtime::live_system()
        ),
        user: format!("Vẽ {what} lên bảng cho tôi"),
        thinking: Some("minimal".into()),
        json: false,
        max_tokens: 4000,
        image: None,
    };
    let models = g.slots(&["gemini-3.5-flash-lite".to_string(), "gemini-3.1-flash-lite".to_string()]);
    let mut all = String::new();
    let (m, t) = g.stream_any(
        &models,
        &r,
        &mut |p| {
            all.push_str(p);
            true
        },
        &mut |m, e, _| eprintln!("{}: {e}", m.split('#').next().unwrap_or(m)),
    )?;
    println!(
        "{} trả lời sau {:.1} s",
        m.split('#').next().unwrap_or(&m),
        t.total_ms / 1000.0
    );
    std::fs::write(out, all.replace("```", "")).map_err(|e| e.to_string())
}

/// The painter as the talk will use it: line by line, then one look.
fn after(what: &str, out: &str, model: Option<&str>) -> Result<(), String> {
    let g = Gemini::waiting(painter::THINKS)?;
    let names: Vec<String> = model.map_or(painter::PAINT_MODELS.iter().map(|m| m.to_string()).collect(), |m| {
        vec![m.into()]
    });
    // Overloaded is the model, not the key: two keys of each are enough, and
    // not always the same two.
    let day = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as usize / 60);
    let mut models: Vec<String> = names
        .iter()
        .flat_map(|n| {
            let s = g.slots(std::slice::from_ref(n));
            (0..s.len().min(2))
                .map(|i| s[(day + i) % s.len()].clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let wish = Wish {
        what: what.to_string(),
        there: Vec::new(),
    };
    let mut b = Board::new();
    let mut kept = String::new();
    let mut faults: Vec<String> = Vec::new();
    for round in 0..=painter::LOOKS {
        let r = if round == 0 {
            painter::first(&wish)
        } else {
            let (w, h) = (1200, 750);
            let rgb = picture(&b, w, h);
            let jpeg = yui_core::frame::jpeg(
                &yui_core::frame::Rgb {
                    width: w,
                    height: h,
                    data: rgb,
                },
                88,
            )?;
            let small = |p: &Path| {
                p.mapped(kurbo::Affine::scale(1000.0 / board::W), 1000.0 / board::W)
                    .to_string()
            };
            let lines: Vec<String> = b.parts().into_iter().map(small).collect();
            painter::look(&wish, &lines, &faults, jpeg)
        };
        let t0 = std::time::Instant::now();
        let mut pen = Pen::default();
        let (mut raw, mut first, mut n, mut bad) = (String::new(), None, 0, 0);
        let mut put = |l: String| {
            first.get_or_insert(t0.elapsed().as_secs_f64());
            match lay(&mut b, &l) {
                Ok(_) => n += 1,
                Err(e) => {
                    bad += 1;
                    eprintln!("  {e}: {}", l.chars().take(90).collect::<String>());
                }
            }
        };
        let (m, _) = g.stream_any(
            &models,
            &r,
            &mut |p| {
                raw.push_str(p);
                pen.push(p).into_iter().for_each(&mut put);
                true
            },
            &mut |m, e, _| {
                eprintln!(
                    "{}: {}",
                    m.split('#').next().unwrap_or(m),
                    e.chars().take(120).collect::<String>()
                )
            },
        )?;
        pen.end().into_iter().for_each(&mut put);
        println!(
            "lượt {round}: {} | nét đầu sau {:.1} s, xong {:.1} s, {n} dòng, {bad} hỏng",
            m.split('#').next().unwrap_or(&m),
            first.unwrap_or(0.0),
            t0.elapsed().as_secs_f64()
        );
        faults = mend(&mut b);
        for f in &faults {
            println!("  còn: {f}");
        }
        // The one that began goes on.
        models.retain(|x| x.split('#').next() == m.split('#').next());
        if round > 0 {
            kept.push_str("=== nhìn lại\n");
        }
        kept.push_str(raw.replace("```", "").trim());
        kept.push('\n');
        std::fs::write(out, &kept).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["but"] => {
            std::fs::create_dir_all("docs/ve").map_err(|e| e.to_string())?;
            sheet(&[brushes()?], 1, "docs/ve/but.png")
        }
        ["anh", ref files @ .., out] if !files.is_empty() => {
            // "ga.txt:0" is the picture before the second look.
            let boards = files
                .iter()
                .map(|f| match f.rsplit_once(':') {
                    Some((f, "0")) => load(f, 0),
                    _ => load(f, 9),
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let Some(d) = std::path::Path::new(out).parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            sheet(&boards, boards.len().min(2), out)
        }
        ["phim", file, dir] => film(file, dir),
        ["chi", out] => notes(out),
        ["that", what, out] => real(what, out),
        ["truoc", what, out] => before(what, out),
        ["sau", what, out] => after(what, out, None),
        ["sau", what, out, model] => after(what, out, Some(model)),
        _ => Err("ve but | ve anh A.yuiboard ... OUT.png".into()),
    }
}
