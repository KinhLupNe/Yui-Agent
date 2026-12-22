//! `yui`: the phase 1 command line (design 11).
//!
//! ```text
//! yui run <file>     run a command file
//! yui do "<line>"    run one command line
//! yui table          print the #N table of the target window
//! yui check <file>   check a command file's syntax (any OS)
//! yui pos            print where the pointer is
//! ```

use std::process::ExitCode;

#[cfg(windows)]
mod ask;
#[cfg(windows)]
mod listen;
#[cfg(windows)]
mod live;

const HELP: &str = "\
yui: tay, não và mắt của Yui (giai đoạn 3)

Cách dùng:
  yui ask \"<yêu cầu>\"  nói yêu cầu bằng lời, ví dụ: yui ask \"mở Notepad rồi gõ lời chào\"
  yui run <file>       chạy file lệnh, mỗi dòng một lệnh
  yui do \"<lệnh>\"      chạy một dòng lệnh, ví dụ: yui do \"click #3\"
  yui table            in bảng #N của cửa sổ đích
  yui check <file>     chỉ kiểm tra cú pháp file lệnh (chạy được trên mọi hệ điều hành)
  yui pos              in vị trí chuột hiện tại
  yui shot [file.jpg]  chụp màn hình có cửa sổ đích như ảnh gửi cho model (mặc định yui-shot.jpg)
  yui live             nói chuyện với Yui (Live): Yui nghe, xem màn hình và làm (--bar cho thanh lệnh)
  yui listen [f.wav]   thử micro: nói một câu, Yui in ra chữ nghe được (--keep để nghe tiếp)

Tùy chọn:
  --target <tên>       cửa sổ đích: một phần tiêu đề hoặc tên exe (notepad, chrome.exe)
  --hwnd <số>          cửa sổ đích theo handle (thanh lệnh yui-bar dùng)
  --delay <giây>       chờ trước khi lấy cửa sổ đang ở trước (mặc định 3 khi không có --target)
  --speed <mức>        deliberate | balanced | fast (mặc định balanced)
  --native             X,Y là pixel vật lý của màn hình, không phải ảnh 1280 px
  --no-verify          không chạy vòng xác minh sau mỗi lệnh
  --log <file>         file log JSONL (mặc định yui-log.jsonl)
  --no-log             không ghi log
  --json               (yui table) in JSON
  --max-turns <n>      (yui ask) số lượt hỏi model tối đa (mặc định 8)
  --before \"<yêu cầu>\"  (yui ask) yêu cầu ngay trước trong cùng cuộc trò chuyện (đã xong hoặc vừa bị nói chen ngang)
  --keep               (yui listen) nghe tiếp sau mỗi câu
  --bar                (yui listen) chế độ cho thanh lệnh: giao thức dòng, nhận on/off trên stdin

Lệnh trong file:
  click [#N | X,Y | +dx,-dy] [right|middle] [double]
  move #N | X,Y | +dx,-dy        down [right]   up [right]
  drag <đích> <đích>             scroll [<đích>] -3
  type [#N] \"một dòng chữ\"       press Ctrl+L          wait 500
  open \"Chrome\"   say \"...\"   confirm \"...\"   done \"...\"
  point #N|X,Y [\"nhãn\"]   (chỉ chỗ, chuột thật đứng yên)
  box #N|X Y W H [\"nhãn\"]  circle X Y R   line X1 Y1 X2 Y2   arrow X1 Y1 X2 Y2 [\"nhãn\"]
  step K X Y [\"nhãn\"]   label X Y \"chữ\"   card X Y \"chữ\"   pen X Y DX DY ...   erase @id   clear
  Dòng trống và dòng bắt đầu bằng // được bỏ qua.

Trong lúc Yui chạy: chạm chuột hoặc phím là tạm dừng, Esc 2 lần là dừng hẳn.
";

#[derive(Debug, Default)]
struct Args {
    cmd: String,
    arg: Option<String>,
    target: Option<String>,
    hwnd: Option<isize>,
    delay: Option<f64>,
    speed: Option<String>,
    native: bool,
    no_verify: bool,
    log: Option<String>,
    no_log: bool,
    json: bool,
    max_turns: Option<usize>,
    before: Option<String>,
    keep: bool,
    bar: bool,
    draw: bool,
    turns: bool,
    no_mic: bool,
    expect: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    let mut positional = Vec::new();
    while let Some(s) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} cần một giá trị"));
        match s.as_str() {
            "--draw" => a.draw = true,
            "--turns" => a.turns = true,
            "--no-mic" => a.no_mic = true,
            "--expect" => a.expect = Some(val("--expect")?),
            "--target" => a.target = Some(val("--target")?),
            "--hwnd" => {
                let v = val("--hwnd")?;
                a.hwnd = Some(v.parse().map_err(|_| format!("--hwnd: \"{v}\" không phải số"))?);
            }
            "--delay" => {
                let v = val("--delay")?;
                a.delay = Some(v.parse().map_err(|_| format!("--delay: \"{v}\" không phải số"))?);
            }
            "--speed" => a.speed = Some(val("--speed")?),
            "--log" => a.log = Some(val("--log")?),
            "--native" => a.native = true,
            "--no-verify" => a.no_verify = true,
            "--no-log" => a.no_log = true,
            "--json" => a.json = true,
            "--keep" => a.keep = true,
            "--bar" => a.bar = true,
            "--before" => a.before = Some(val("--before")?),
            "--max-turns" => {
                let v = val("--max-turns")?;
                a.max_turns = Some(v.parse().map_err(|_| format!("--max-turns: \"{v}\" không phải số"))?);
            }
            "-h" | "--help" | "help" => {
                a.cmd = "help".into();
                return Ok(a);
            }
            s if s.starts_with("--") => return Err(format!("không biết tùy chọn {s}")),
            _ => positional.push(s),
        }
    }
    let mut p = positional.into_iter();
    a.cmd = p.next().unwrap_or_else(|| "help".into());
    a.arg = p.next();
    if let Some(extra) = p.next() {
        return Err(format!("thừa tham số \"{extra}\" (nhớ đặt lệnh trong ngoặc kép)"));
    }
    Ok(a)
}

fn read_script(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("không đọc được {path}: {e}"))
}

fn check(path: &str) -> ExitCode {
    let text = match read_script(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(3);
        }
    };
    match yui_core::command::parse_script(&text) {
        Ok(lines) => {
            println!("OK: {} lệnh", lines.len());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Lỗi cú pháp, {e}");
            ExitCode::from(3)
        }
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(3);
        }
    };
    match args.cmd.as_str() {
        "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        "check" => match &args.arg {
            Some(p) => check(p),
            None => {
                eprintln!("yui check <file>");
                ExitCode::from(3)
            }
        },
        #[cfg(windows)]
        "listen" => listen::main(&args),
        #[cfg(windows)]
        "live" => live::main(&args),
        #[cfg(windows)]
        "hands" => live::hands_once(&args),
        #[cfg(not(windows))]
        "listen" | "live" => platform::main(&args),
        "run" | "do" | "table" | "pos" | "ask" | "shot" => platform::main(&args),
        other => {
            eprintln!("không biết lệnh \"{other}\"\n\n{HELP}");
            ExitCode::from(3)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::Args;
    use std::process::ExitCode;

    pub fn main(args: &Args) -> ExitCode {
        eprintln!("yui {} chỉ chạy trên Windows. Trên hệ này chỉ có yui check.", args.cmd);
        ExitCode::from(4)
    }
}

#[cfg(windows)]
pub(crate) mod platform {
    use super::{Args, read_script};
    use std::io::{BufRead, Write};
    use std::process::ExitCode;
    use std::sync::mpsc;
    use std::time::Duration;

    use yui_core::command::{Line, parse_line, parse_script};
    use yui_core::log::Log;
    use yui_core::motion::Speed;
    use yui_win::exec::{self, Options, Outcome, Report, Session};
    use yui_win::focus::{self, Win};
    use yui_win::state::{self, Control};
    use yui_win::{desktop, input};

    pub(crate) fn fail(msg: impl std::fmt::Display, code: u8) -> ExitCode {
        eprintln!("{msg}");
        ExitCode::from(code)
    }

    pub(crate) fn pick_target(args: &Args) -> Result<Win, String> {
        if let Some(h) = args.hwnd {
            let w = Win(h);
            if !focus::exists(w) {
                return Err(format!("cửa sổ {h} không còn nữa"));
            }
            return Ok(w);
        }
        if let Some(q) = &args.target {
            let w = focus::find(q)?;
            if let Some(d) = args.delay {
                std::thread::sleep(Duration::from_secs_f64(d));
            }
            return Ok(w);
        }
        let d = args.delay.unwrap_or(3.0);
        if d > 0.0 {
            println!("Chuyển sang cửa sổ cần điều khiển trong {d} giây...");
            std::thread::sleep(Duration::from_secs_f64(d));
        }
        let w = focus::foreground();
        if w.is_null() {
            return Err("không có cửa sổ nào ở trước".into());
        }
        Ok(w)
    }

    pub(crate) fn options(args: &Args) -> Result<Options, String> {
        let speed = match &args.speed {
            None => Speed::Balanced,
            Some(s) => {
                Speed::parse(s).ok_or_else(|| format!("--speed: \"{s}\" không phải deliberate, balanced hay fast"))?
            }
        };
        Ok(Options {
            speed,
            verify: !args.no_verify,
            native_frame: args.native,
            table: true,
        })
    }

    pub(crate) fn log(args: &Args) -> Log {
        if args.no_log {
            return Log::off();
        }
        let path = args.log.clone().unwrap_or_else(|| "yui-log.jsonl".into());
        match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => Log::new(Box::new(f)),
            Err(e) => {
                eprintln!("không mở được log {path}: {e}; chạy tiếp không log");
                Log::off()
            }
        }
    }

    fn session(args: &Args) -> Result<Session, String> {
        let target = pick_target(args)?;
        let s = Session::new(target, options(args)?, log(args))?;
        println!("Cửa sổ đích: \"{}\"", focus::title(target));
        Ok(s)
    }

    pub fn main(args: &Args) -> ExitCode {
        if let Err(e) = exec::init() {
            return fail(format!("Không khởi động được: {e}"), 1);
        }
        match args.cmd.as_str() {
            "pos" => pos(),
            "shot" => shot(args),
            "ask" => crate::ask::ask(args),
            "table" => table(args),
            "do" => {
                let Some(src) = &args.arg else {
                    return fail("yui do \"<lệnh>\"", 3);
                };
                match parse_line(src) {
                    Ok(command) => run(
                        args,
                        vec![Line {
                            number: 1,
                            source: src.trim().to_string(),
                            command,
                        }],
                    ),
                    Err(e) => fail(format!("Lỗi cú pháp: {e}"), 3),
                }
            }
            "run" => {
                let Some(path) = &args.arg else {
                    return fail("yui run <file>", 3);
                };
                let text = match read_script(path) {
                    Ok(t) => t,
                    Err(e) => return fail(e, 3),
                };
                match parse_script(&text) {
                    Ok(lines) if lines.is_empty() => fail("file không có lệnh nào", 3),
                    Ok(lines) => run(args, lines),
                    Err(e) => fail(format!("Lỗi cú pháp, {e}. Chưa chạy dòng nào."), 3),
                }
            }
            _ => unreachable!(),
        }
    }

    /// Save what the model would see: the target's monitor, shrunk, JPEG.
    fn shot(args: &Args) -> ExitCode {
        let target = match pick_target(args) {
            Ok(t) => t,
            Err(e) => return fail(e, 1),
        };
        let opts = match options(args) {
            Ok(o) => o,
            Err(e) => return fail(e, 3),
        };
        let s = match Session::new(target, opts, Log::off()) {
            Ok(s) => s,
            Err(e) => return fail(e, 1),
        };
        let t0 = std::time::Instant::now();
        let Some(jpeg) = s.screenshot(Duration::from_secs(2)) else {
            return fail(
                format!(
                    "không chụp được màn hình: {}",
                    s.eyes_error.as_deref().unwrap_or("chưa có khung hình nào")
                ),
                1,
            );
        };
        let path = args.arg.clone().unwrap_or_else(|| "yui-shot.jpg".into());
        if let Err(e) = std::fs::write(&path, &jpeg) {
            return fail(format!("không ghi được {path}: {e}"), 1);
        }
        println!(
            "Đã lưu {path}: {}x{} px, {} KB, {:.0} ms (màn hình {},{} {}x{}, chụp bằng {})",
            s.frame.width,
            s.frame.height,
            jpeg.len() / 1024,
            t0.elapsed().as_secs_f64() * 1000.0,
            s.frame.region.x,
            s.frame.region.y,
            s.frame.region.w,
            s.frame.region.h,
            s.eyes_source().unwrap_or_default()
        );
        ExitCode::SUCCESS
    }

    fn pos() -> ExitCode {
        let d = desktop::desktop();
        let (x, y) = desktop::cursor();
        let m = d.nearest(x as f64, y as f64);
        println!("Chuột: {x},{y} (pixel vật lý)");
        if let Some(m) = m {
            let f = yui_core::coords::Frame::scaled(m.rect, yui_core::coords::IMAGE_LONG_SIDE);
            let (ix, iy) = f.to_image(x as f64, y as f64);
            println!(
                "Trên ảnh {}x{}: {ix},{iy}  (scale {:.0}%)",
                f.width,
                f.height,
                m.scale * 100.0
            );
        }
        for (i, m) in d.monitors.iter().enumerate() {
            let r = m.rect;
            println!(
                "Màn {}: {},{} {}x{} scale {:.0}%{}",
                i + 1,
                r.x,
                r.y,
                r.w,
                r.h,
                m.scale * 100.0,
                if m.primary { " (chính)" } else { "" }
            );
        }
        ExitCode::SUCCESS
    }

    fn table(args: &Args) -> ExitCode {
        let s = match session(args) {
            Ok(s) => s,
            Err(e) => return fail(e, 1),
        };
        if args.json {
            match serde_json::to_string_pretty(&serde_json::json!({
                "window": focus::title(s.target),
                "frame": s.frame,
                "elements": s.table,
            })) {
                Ok(j) => println!("{j}"),
                Err(e) => return fail(e, 1),
            }
        } else {
            println!(
                "Ảnh {}x{} phủ vùng {:?} (tọa độ dưới đây là pixel trên ảnh)",
                s.frame.width, s.frame.height, s.frame.region
            );
            for l in s.table_lines() {
                println!("{l}");
            }
            if s.table.is_empty() {
                println!("(không có phần tử nào thao tác được)");
            }
        }
        ExitCode::SUCCESS
    }

    pub(crate) fn print_report(line: &Line, r: &Report) {
        let mut s = format!("✓ dòng {}: {}", line.number, line.source);
        if let Some(v) = r.verdict {
            s.push_str(&format!("  [{}]", v.text()));
        }
        if let Some(n) = &r.note {
            s.push_str(&format!("  ({n})"));
        }
        println!("{s}");
    }

    /// Wait for the user's word while paused: Enter goes on, q quits. Esc
    /// twice meanwhile also quits.
    pub(crate) fn ask_resume(rx: &mpsc::Receiver<String>) -> bool {
        print!("Enter để tiếp tục, q rồi Enter để thoát: ");
        let _ = std::io::stdout().flush();
        loop {
            if state::control() == Control::Stopped {
                println!();
                return false;
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(s) => return !s.trim().eq_ignore_ascii_case("q"),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return false,
            }
        }
    }

    /// The console's lines, read on a thread (so Esc twice can still stop
    /// while Yui waits for an answer).
    pub(crate) fn stdin_lines() -> mpsc::Receiver<String> {
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for l in std::io::stdin().lock().lines() {
                if tx.send(l.unwrap_or_default()).is_err() {
                    break;
                }
            }
        });
        rx
    }

    fn run(args: &Args, lines: Vec<Line>) -> ExitCode {
        let mut s = match session(args) {
            Ok(s) => s,
            Err(e) => return fail(e, 1),
        };
        println!(
            "Chạy {} lệnh. Chạm chuột/phím để tạm dừng, Esc 2 lần để dừng hẳn.",
            lines.len()
        );
        let rx = stdin_lines();
        run_lines(&mut s, &lines, &rx)
    }

    /// Run lines on a session, asking the user after a pause.
    pub(crate) fn run_lines(s: &mut Session, lines: &[Line], rx: &mpsc::Receiver<String>) -> ExitCode {
        let mut from = 0;
        loop {
            match s.run(lines, from, &mut print_report) {
                Outcome::Done => {
                    println!("Xong.");
                    if s.on_screen() {
                        if !s.shapes().is_empty() {
                            println!("🖍 Hình đang hiện trên màn hình. Esc để tắt (tự tắt sau 30 giây).");
                        }
                        s.linger(Duration::from_secs(30));
                        s.end();
                    }
                    return ExitCode::SUCCESS;
                }
                Outcome::Failed { index, error } => {
                    let l = &lines[index];
                    return fail(
                        format!(
                            "✗ dòng {}: {}\n  Lỗi: {error}\n  Đã hủy các dòng sau và nhả hết phím, nút chuột.",
                            l.number, l.source
                        ),
                        1,
                    );
                }
                Outcome::Stopped { index } => {
                    input::cleanup(true);
                    return fail(format!("■ Dừng hẳn ở dòng {}.", lines[index].number), 2);
                }
                Outcome::Paused { index, redo } => {
                    let l = &lines[index];
                    println!(
                        "⏸ Tạm dừng ở dòng {}: {} (bạn vừa chạm chuột hoặc phím). Đã nhả hết phím và nút chuột.",
                        l.number, l.source
                    );
                    if !redo {
                        println!("  Dòng này đã làm được một phần, khi tiếp tục sẽ chạy từ dòng sau.");
                    }
                    if !ask_resume(rx) {
                        return fail("■ Đã thoát.", 2);
                    }
                    println!("Tiếp tục sau 2 giây, đừng chạm chuột...");
                    std::thread::sleep(Duration::from_secs(2));
                    if state::control() == Control::Stopped {
                        return fail("■ Đã thoát.", 2);
                    }
                    s.resume();
                    from = if redo { index } else { index + 1 };
                    if from >= lines.len() {
                        println!("Xong.");
                        return ExitCode::SUCCESS;
                    }
                }
            }
        }
    }
}
