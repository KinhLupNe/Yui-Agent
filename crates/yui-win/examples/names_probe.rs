//! Try the name finder and the window mover on a real window, by hand:
//!
//!   names_probe find  <title part> <button name> <text> [rounds]
//!   names_probe text  <title part> <text>...
//!   names_probe place <title part>
//!   names_probe at    <x> <y>        what is under a point (names cut short)
//!
//! The title part must match exactly one open window, so a window that was
//! not meant is never read or moved. No mouse, no keyboard. Rectangles are
//! physical pixels: `x,y,w,h`.

#[cfg(windows)]
fn main() {
    if let Err(e) = probe::run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod probe {
    use std::time::{Duration, Instant};

    use yui_core::aim;
    use yui_core::coords::Rect;
    use yui_core::place::Place;
    use yui_win::focus::Win;
    use yui_win::names::{Finder, Words};
    use yui_win::{desktop, place};

    /// What Yui itself waits.
    const WAIT: Duration = Duration::from_millis(900);
    /// Long enough to learn the real time of a slow answer.
    const PATIENT: Duration = Duration::from_secs(10);

    fn show(r: Rect) -> String {
        format!("{},{},{},{}", r.x, r.y, r.w, r.h)
    }

    fn window(part: &str) -> Result<Win, String> {
        let all = place::open_windows();
        let hits: Vec<_> = all.iter().filter(|(_, t, _)| t.contains(part)).collect();
        match hits[..] {
            [(w, ..)] => Ok(*w),
            _ => Err(format!("{} windows have \"{part}\" in the title, need one", hits.len())),
        }
    }

    pub fn run() -> Result<(), String> {
        desktop::init_dpi();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args[..] {
            ["find", part, button, text] => find(window(part)?, button, text, 5),
            ["find", part, button, text, n] => find(window(part)?, button, text, n.parse().unwrap_or(5)),
            ["text", part, ref texts @ ..] if !texts.is_empty() => written(window(part)?, texts),
            ["at", x, y] => under(x.parse().unwrap_or(0), y.parse().unwrap_or(0)),
            ["place", part] => moves(window(part)?),
            _ => Err("names_probe find <title part> <button> <text> [rounds] | text <title part> <text>... | place <title part>".into()),
        }
    }

    fn timed(label: &str, t: Instant) {
        let ms = t.elapsed().as_millis();
        let late = if ms > WAIT.as_millis() { "  OVER 900 ms" } else { "" };
        println!("{label}: {ms} ms{late}");
    }

    fn find(w: Win, button: &str, text: &str, rounds: u32) -> Result<(), String> {
        println!("window {}", show(place::seen_rect(w)));
        let f = Finder::start();
        let ask = aim::ask(button);
        let mut near = None;
        for i in 1..=rounds {
            let words = Words {
                text: text.into(),
                whole: true,
                para: false,
            };
            let t = Instant::now();
            let n = f.ask(w, Some(words), None, PATIENT).ok_or("no answer in 10 s")?;
            timed(&format!("round {i} names + text"), t);
            let hit = aim::pick(&ask, &n.nodes).map(|k| &n.nodes[k]);
            match hit {
                Some(b) => println!("  button \"{}\" role {} at {}", b.name, b.role, show(b.rect)),
                None => println!("  button not found among {} names", n.nodes.len()),
            }
            for h in &n.hits {
                let at: Vec<String> = h.lines.iter().map(|r| show(*r)).collect();
                println!("  text \"{}\" at {}", h.text, at.join(" | "));
            }
            near = n.hits.first().map(|h| aim_box(&h.lines)).or(near);
        }
        // A rough box like the picture gives: a little off on every side.
        let Some(b) = near else {
            return Err("the text was not found, so no box to measure".into());
        };
        let rough = Rect {
            x: b.x - 12,
            y: b.y - 6,
            w: b.w + 30,
            h: b.h + 10,
        };
        for i in 1..=rounds {
            let t = Instant::now();
            let n = f.ask(w, None, Some(rough), PATIENT).ok_or("no answer in 10 s")?;
            timed(&format!("round {i} lines in {}", show(rough)), t);
            for l in &n.lines {
                let at: Vec<String> = l.lines.iter().map(|r| show(*r)).collect();
                println!("  line \"{}\" at {}", l.text, at.join(" | "));
            }
        }
        Ok(())
    }

    /// Exactly what the app says about each text: the words of the range it
    /// answers with must be the words asked for.
    fn written(w: Win, texts: &[&str]) -> Result<(), String> {
        let f = Finder::start();
        // The first question only wakes a browser's accessibility.
        f.ask(w, None, None, PATIENT);
        std::thread::sleep(Duration::from_millis(500));
        let mut bad = 0;
        for text in texts {
            let words = Words {
                text: (*text).into(),
                whole: false,
                para: false,
            };
            let n = f.ask(w, Some(words), None, PATIENT).ok_or("no answer in 10 s")?;
            let right = !n.hits.is_empty() && n.hits.iter().all(|h| h.text.to_lowercase() == text.to_lowercase());
            bad += !right as u32;
            println!("{} \"{text}\"", if right { "ok " } else { "BAD" });
            for h in &n.hits {
                let at: Vec<String> = h.lines.iter().map(|r| show(*r)).collect();
                println!("  \"{}\" at {}", h.text, at.join(" | "));
            }
        }
        if bad > 0 {
            Err(format!("{bad} texts wrong or missing"))
        } else {
            Ok(())
        }
    }

    /// The box around all lines.
    fn aim_box(lines: &[Rect]) -> Rect {
        lines.iter().skip(1).fold(lines[0], |a, r| {
            Rect::from_ltrb(
                a.x.min(r.x),
                a.y.min(r.y),
                a.right().max(r.right()),
                a.bottom().max(r.bottom()),
            )
        })
    }

    fn under(x: i32, y: i32) -> Result<(), String> {
        let f = Finder::start();
        for i in 1..=3 {
            let t = Instant::now();
            let n = f.at(x, y, PATIENT).ok_or("no answer in 10 s")?;
            timed(&format!("round {i} at {x},{y}"), t);
            for e in &n {
                let name: String = e.name.chars().take(12).collect();
                println!("  role {} \"{name}\" grid {:?} at {}", e.role, e.grid, show(e.rect));
            }
            println!("  → {:?}", aim::under(&n).map(|e| (aim::sort_name(e.role), e.rect)));
        }
        Ok(())
    }

    fn moves(w: Win) -> Result<(), String> {
        let start = place::seen_rect(w);
        println!("start {}", show(start));
        let mut bad = 0;
        for to in [Place::Aside, Place::Left, Place::Right, Place::Max, Place::Restore] {
            let t = Instant::now();
            let said = place::put(w, to, None, None);
            timed(&to.to_string(), t);
            bad += said.is_err() as u32;
            println!("  {said:?}\n  now {}", show(place::seen_rect(w)));
        }
        if bad > 0 {
            Err(format!("{bad} moves failed"))
        } else {
            Ok(())
        }
    }
}
