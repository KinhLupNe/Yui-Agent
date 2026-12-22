//! The one place that knows what is being done and for whom. Every sentence
//! of the user is a request; every call of the model is an order that
//! belongs to one. Whether an order runs, waits, shares a receipt or is
//! dropped is decided here and nowhere else.

use crate::voice;

pub type Ms = u64;

/// How soon after a receipt a call can still have been written without it.
const CROSSED: Ms = 500;
/// A call this soon after a sentence was written before the model heard it
/// (the quickest answer measured took 336 ms).
pub const BEFORE_HEARD: Ms = 200;

/// What part of the computer an order is using right now. The user's own
/// hand only gets in the way of the same part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Pointer,
    Keyboard,
    /// Looking, drawing, waiting: nobody is in anybody's way.
    Passive,
}

/// What a sentence of the user was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Something to do, with nothing else under way.
    New,
    /// Something more to do; what is under way goes on.
    More,
    /// The request under way, put another way.
    Fix,
    Stop,
    /// "ừ", "ok": changes nothing.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Running,
    /// Its receipt is written.
    Over,
}

/// How an order ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Reached,
    Failed,
    /// It may have taken effect: nobody repeats it by themselves.
    Unclear,
    /// It never started.
    Dropped,
}

/// How far an order got before one of its lines failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tried {
    /// Lines done.
    pub done: usize,
    /// Some of them without anybody seeing what they did.
    pub vague: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub end: End,
    pub text: String,
    pub tried: Tried,
}

/// A call as it comes from the model.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub id: String,
    /// The tool, and what it was called with, for whoever runs it.
    pub tool: String,
    pub body: String,
    /// What it asks for, in one spelling: two calls with the same key ask
    /// for the same thing.
    pub key: String,
    /// It points with bare numbers, or types into whatever has the focus:
    /// good only for the picture it was written from.
    pub blind: bool,
    /// Doing it once more is another thing done (scroll, a key, "Next").
    pub repeats: bool,
    /// Doing it again reaches the same goal again (choose a cell, set).
    pub safe: bool,
    /// It goes to whatever has the keyboard: only right when what was asked
    /// before it worked.
    pub leans: bool,
    /// Only looks: never shares a receipt with an older look.
    pub looks: bool,
    /// When the newest picture the model had seen was taken.
    pub seen: Ms,
    /// The window in front when it was written ([`super::World::place`]).
    pub place: u64,
}

#[derive(Debug, Clone)]
pub struct Order {
    pub no: u64,
    /// The calls that wait for this order: the first, and its twins.
    calls: Vec<String>,
    pub request: u64,
    pub edition: u32,
    pub call: Call,
    pub state: State,
    /// The same order failed before, this far: what must not be done twice
    /// is not done again.
    pub resume: Option<Tried>,
    /// When something was last done whose effect nobody saw: until a while
    /// after that the app may still show how things were.
    pub unsure: Option<Ms>,
    pub written: Ms,
    receipt: Option<Receipt>,
    told: Ms,
}

/// Whether the running order may go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum May {
    Go,
    /// The user is in the middle of a sentence.
    Hold,
    No(String),
}

/// An answer for the model: to a call, or as news when the server has
/// forgotten the call.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub call: String,
    pub tool: String,
    pub receipt: Receipt,
    pub news: bool,
}

#[derive(Debug, Default)]
pub struct Ledger {
    /// The request the next call answers, and how often it was put another
    /// way.
    request: u64,
    edition: u32,
    /// When it was said, and what was the request before it.
    opened: Ms,
    before: (u64, u32),
    /// That sentence took back what was asked before it.
    took_back: bool,
    /// The last requests in the user's words.
    words: Vec<(u64, String)>,
    orders: Vec<Order>,
    next_no: u64,
    /// The user said stop: nothing starts until they ask for something.
    locked: bool,
    /// The user is talking right now.
    talking: bool,
    /// What they are saying is a request already: more of the same
    /// sentence is not another one.
    counted: bool,
    /// Why the running order must end.
    cut: Option<String>,
    /// When something last changed the screen, and which order did.
    changed: Ms,
    changed_by: u64,
    unsure: Option<Ms>,
    /// Calls the server no longer waits for.
    forgotten: Vec<String>,
}

impl Ledger {
    pub fn running(&self) -> Option<&Order> {
        self.orders.iter().find(|o| o.state == State::Running)
    }

    pub fn working(&self) -> bool {
        self.orders.iter().any(|o| o.state != State::Over)
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    /// What runs now has to end: the hands are stopped at once.
    pub fn cut(&self) -> bool {
        self.cut.is_some() && self.running().is_some()
    }

    pub fn request(&self) -> (u64, u32) {
        (self.request, self.edition)
    }

    /// The user began to speak, or fell silent.
    pub fn talking(&mut self, on: bool) {
        self.talking = on;
        if on {
            self.counted = false;
        }
    }

    /// The sentence being said was taken in as a request.
    pub fn counted(&self) -> bool {
        self.counted
    }

    /// Words heard so far of a sentence that is not over: only an order to
    /// stop is taken this early. None: it was no stop.
    pub fn hearing(&mut self, text: &str, now: Ms) -> Option<Vec<Reply>> {
        let stop = voice::is_stop(text) || self.working() && voice::wants_stop(text);
        stop.then(|| self.stop("người dùng bảo dừng", now))
    }

    /// A sentence of the user, or all of it so far when a pause ended a
    /// part of it.
    pub fn heard(&mut self, text: &str, now: Ms) -> (Said, Vec<Reply>) {
        if voice::is_stop(text) {
            return (Said::Stop, self.stop("người dùng bảo dừng", now));
        }
        if filler(text) {
            return (Said::Nothing, Vec::new());
        }
        if self.working() && voice::wants_stop(text) {
            // Stop, and something new in the same breath.
            let replies = self.stop("người dùng bảo dừng rồi nói việc khác", now);
            self.open(now);
            self.counted = true;
            self.worded(text);
            return (Said::New, replies);
        }
        let fix = self.working() && voice::is_change(text);
        if fix {
            self.edition += 1;
            let why = "người dùng vừa sửa ý";
            self.cut = self.running().map(|_| why.to_string());
            let (r, e) = (self.request, self.edition);
            // What runs right now is what they see and speak of, even when
            // it is from the sentence before.
            let on = self.running().map(|o| o.request);
            let replies = self.drop_waiting(why, now, |o| o.request == r && o.edition < e || Some(o.request) == on);
            self.locked = false;
            self.opened = now;
            self.took_back = true;
            self.counted = true;
            return (Said::Fix, replies);
        }
        let said = if self.working() { Said::More } else { Said::New };
        // A stop in the first half, a request in the second.
        if !self.counted || self.locked {
            self.open(now);
        }
        self.counted = true;
        self.worded(text);
        (said, Vec::new())
    }

    /// The words of the request that is open, as far as they were heard. A
    /// change of it does not rename it.
    pub fn worded(&mut self, text: &str) {
        if voice::is_stop(text) || filler(text) || self.edition > 0 {
            return;
        }
        self.words.retain(|(r, _)| *r != self.request && *r + 8 > self.request);
        self.words.push((self.request, text.to_string()));
    }

    /// What the work going on is called: the request it is for, in the
    /// user's own words. None when no order is open.
    pub fn title(&self) -> Option<String> {
        let open = |o: &&Order| o.receipt.is_none();
        self.running()
            .or_else(|| self.orders.iter().find(open))
            .and_then(|o| self.named(o.request))
    }

    /// What was asked for last, by its words.
    pub fn asked(&self) -> Option<String> {
        self.named(self.request)
    }

    fn named(&self, r: u64) -> Option<String> {
        let (_, t) = self.words.iter().find(|(n, _)| *n == r)?;
        voice::title(t)
    }

    fn open(&mut self, now: Ms) {
        self.opened = now;
        self.before = (self.request, self.edition);
        self.took_back = self.locked;
        self.request += 1;
        self.edition = 0;
        self.locked = false;
    }

    /// Everything not done yet is dropped, and nothing starts any more.
    pub fn stop(&mut self, why: &str, now: Ms) -> Vec<Reply> {
        self.locked = true;
        if self.running().is_some() {
            self.cut = Some(why.to_string());
        }
        self.drop_waiting(why, now, |_| true)
    }

    fn drop_waiting(&mut self, why: &str, now: Ms, which: impl Fn(&Order) -> bool) -> Vec<Reply> {
        let nos: Vec<u64> = self
            .orders
            .iter()
            .filter(|o| o.state == State::Waiting && which(o))
            .map(|o| o.no)
            .collect();
        nos.into_iter()
            .flat_map(|no| {
                self.close(
                    no,
                    Receipt {
                        end: End::Dropped,
                        text: format!("CHƯA LÀM, chưa chạm gì: {why}."),
                        tried: Tried::default(),
                    },
                    now,
                )
            })
            .collect()
    }

    /// A call of the model. The replies are for calls answered at once;
    /// with none, its receipt comes later.
    pub fn call(&mut self, call: Call, now: Ms) -> Vec<Reply> {
        let (id, tool) = (call.id.clone(), call.tool.clone());
        let at_once = |end, text: String| {
            vec![Reply {
                call: id.clone(),
                tool: tool.clone(),
                receipt: Receipt {
                    end,
                    text,
                    tried: Tried::default(),
                },
                news: false,
            }]
        };
        if self.locked {
            return at_once(
                End::Dropped,
                "CHƯA LÀM, chưa chạm gì: người dùng đã bảo dừng; đợi họ nói việc mới.".into(),
            );
        }
        if self.took_back && now < self.opened + BEFORE_HEARD && !call.looks {
            return at_once(
                End::Dropped,
                "CHƯA LÀM, chưa chạm gì: lệnh này viết trước câu người dùng vừa nói lại; làm theo câu mới.".into(),
            );
        }
        let (mut request, mut edition) = (self.request, self.edition);
        if now < self.opened + BEFORE_HEARD
            && self
                .orders
                .iter()
                .any(|o| (o.request, o.edition) == self.before && o.call.key == call.key)
        {
            (request, edition) = self.before;
        }
        let mut resume = None;
        if !call.looks
            && let Some(o) = self
                .orders
                .iter_mut()
                .rev()
                .find(|o| o.request == request && o.edition == edition && o.call.key == call.key)
        {
            match (&o.receipt, o.state) {
                (Some(r), State::Over) => match r.end {
                    // Written with the receipt at hand: done again on purpose.
                    End::Reached | End::Unclear if call.repeats && now >= o.told + CROSSED => {}
                    // Something else was done since: the goal may be lost.
                    End::Reached | End::Unclear if call.safe && self.changed_by != o.no => {}
                    End::Reached | End::Unclear => {
                        let text = format!("ĐÃ LÀM RỒI, không làm lại. Kết quả lúc nãy:\n{}", r.text);
                        return at_once(r.end, text);
                    }
                    End::Failed => resume = Some(r.tried),
                    End::Dropped => {}
                },
                _ => {
                    o.calls.push(call.id);
                    return Vec::new();
                }
            }
        }
        if call.blind && (call.seen <= self.changed && self.changed > 0 || self.working()) {
            return at_once(
                End::Dropped,
                "CHƯA LÀM, chưa chạm gì: lệnh dùng số hoặc gõ phím này viết theo hình cũ. Nhìn hình mới rồi gọi lại, tốt nhất bằng tên của thứ đó."
                    .into(),
            );
        }
        self.next_no += 1;
        self.orders.push(Order {
            no: self.next_no,
            calls: vec![call.id.clone()],
            request,
            edition,
            call,
            state: State::Waiting,
            resume,
            unsure: None,
            written: now,
            receipt: None,
            told: 0,
        });
        // What is long over is only kept to know a repeated call.
        if self.orders.len() > 200 {
            let old = self.request.saturating_sub(3);
            self.orders.retain(|o| o.state != State::Over || o.request >= old);
        }
        Vec::new()
    }

    /// The next order to run, if one may start now.
    pub fn start(&mut self) -> Option<Order> {
        if self.locked || self.running().is_some() {
            return None;
        }
        self.cut = None;
        let o = self.orders.iter_mut().find(|o| o.state == State::Waiting)?;
        o.state = State::Running;
        o.unsure = self.unsure;
        Some(o.clone())
    }

    /// Asked before every single touch.
    pub fn may(&self, no: u64) -> May {
        if self.running().is_none_or(|o| o.no != no) {
            return May::No("lệnh này không còn chạy".into());
        }
        if let Some(why) = &self.cut {
            return May::No(why.clone());
        }
        if self.talking {
            return May::Hold;
        }
        May::Go
    }

    /// The user's own hand on the mouse or the keyboard, while the running
    /// order uses `using`.
    pub fn touched(&mut self, by: Scope, using: Scope) {
        if by == using && by != Scope::Passive && self.running().is_some() && self.cut.is_none() {
            self.cut = Some(match by {
                Scope::Pointer => "người dùng đang dùng chuột".into(),
                _ => "người dùng đang gõ phím".into(),
            });
        }
    }

    /// The running order is over. `touched`: it did something to the
    /// computer, so pictures from before are old.
    pub fn finish(&mut self, no: u64, receipt: Receipt, touched: bool, now: Ms) -> Vec<Reply> {
        if touched {
            self.changed = now;
            self.changed_by = no;
            if receipt.end != End::Reached {
                self.unsure = Some(now);
            }
        }
        self.cut = None;
        let lost = receipt.end == End::Failed;
        let mut replies = self.close(no, receipt, now);
        // "Click B2" did not work: "type 100" would land somewhere else.
        while lost
            && let Some(o) = self.orders.iter().find(|o| o.state == State::Waiting)
            && o.call.leans
        {
            let why = "lệnh ngay trước nó không làm được, chữ sẽ vào nhầm chỗ";
            let text = format!("CHƯA LÀM, chưa chạm gì: {why}.");
            replies.extend(self.close(
                o.no,
                Receipt {
                    end: End::Dropped,
                    text,
                    tried: Tried::default(),
                },
                now,
            ));
        }
        replies
    }

    fn close(&mut self, no: u64, receipt: Receipt, now: Ms) -> Vec<Reply> {
        let Some(o) = self.orders.iter_mut().find(|o| o.no == no && o.state != State::Over) else {
            return Vec::new();
        };
        o.state = State::Over;
        o.told = now;
        o.receipt = Some(receipt.clone());
        let calls = std::mem::take(&mut o.calls);
        let tool = o.call.tool.clone();
        calls
            .into_iter()
            .map(|call| {
                let gone = self.forgotten.iter().position(|f| *f == call);
                if let Some(i) = gone {
                    self.forgotten.swap_remove(i);
                }
                Reply {
                    call,
                    tool: tool.clone(),
                    receipt: receipt.clone(),
                    news: gone.is_some(),
                }
            })
            .collect()
    }

    /// The server no longer waits for these calls (it drops them whenever
    /// the user speaks). What they asked for is still wanted unless the
    /// user's words say otherwise; the receipts are told as news.
    pub fn forget(&mut self, calls: &[String]) {
        for c in calls {
            let open = self
                .orders
                .iter()
                .any(|o| o.state != State::Over && o.calls.contains(c));
            if open && !self.forgotten.contains(c) {
                self.forgotten.push(c.clone());
            }
        }
    }

    /// Another session takes over the talk: no old call has an answer there.
    pub fn forget_all(&mut self) {
        let open: Vec<String> = self
            .orders
            .iter()
            .filter(|o| o.state != State::Over)
            .flat_map(|o| o.calls.clone())
            .collect();
        self.forget(&open);
    }
}

/// Sounds that ask for nothing.
fn filler(text: &str) -> bool {
    const WORDS: [&str; 26] = [
        "ừ", "ừm", "ờ", "à", "ạ", "ok", "oke", "okay", "vâng", "dạ", "rồi", "đúng", "được", "tốt", "hay", "cảm", "ơn",
        "nhé", "nha", "yes", "uh", "um", "hmm", "ha", "haha", "đó",
    ];
    let w: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    w.iter().all(|w| WORDS.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, key: &str) -> Call {
        Call {
            id: id.into(),
            key: key.into(),
            ..Default::default()
        }
    }

    /// A new sentence, from its first word to its end.
    fn said(l: &mut Ledger, text: &str, now: Ms) -> (Said, Vec<Reply>) {
        l.talking(true);
        let r = l.heard(text, now);
        l.talking(false);
        r
    }

    fn ok() -> Receipt {
        Receipt {
            end: End::Reached,
            text: "ĐẠT".into(),
            tried: Tried::default(),
        }
    }

    #[test]
    fn a_call_written_twice_runs_once_and_both_are_answered() {
        let mut l = Ledger::default();
        assert_eq!(said(&mut l, "mở một bảng trống", 0).0, Said::New);
        assert!(l.call(call("a", "click blank"), 10).is_empty());
        let o = l.start().unwrap();
        // Again while it runs: the same order.
        assert!(l.call(call("b", "click blank"), 20).is_empty());
        let r = l.finish(o.no, ok(), true, 30);
        assert_eq!(r.iter().map(|r| r.call.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(l.start().is_none());
        // Again right after: the old receipt.
        let r = l.call(call("c", "click blank"), 5000);
        assert!(r[0].receipt.text.contains("ĐÃ LÀM RỒI"));
        // The user asks again: done again.
        said(&mut l, "mở thêm một bảng trống nữa", 6000);
        assert!(l.call(call("d", "click blank"), 6400).is_empty());
        assert!(l.start().is_some());
    }

    #[test]
    fn a_twin_that_crosses_the_next_sentence_is_still_a_twin() {
        let mut l = Ledger::default();
        said(&mut l, "thu nhỏ cửa sổ", 0);
        l.call(call("a", "window left"), 400);
        l.start().unwrap();
        said(&mut l, "mở một bảng trống", 1000);
        l.call(call("b", "window left"), 1050);
        assert_eq!(l.orders.len(), 1);
        // Late enough to be an answer: it was asked for again.
        l.call(call("c", "window left"), 1400);
        assert_eq!(l.orders.len(), 2);
    }

    #[test]
    fn next_can_be_pressed_three_times_but_not_by_accident() {
        let mut l = Ledger::default();
        said(&mut l, "sang ba trang", 0);
        let next = |id: &str| Call {
            repeats: true,
            ..call(id, "click next")
        };
        l.call(next("a"), 0);
        let o = l.start().unwrap();
        l.finish(o.no, ok(), true, 1000);
        // It crossed the receipt on the way.
        assert_eq!(l.call(next("b"), 1100).len(), 1);
        assert!(l.call(next("c"), 2000).is_empty());
        assert!(l.start().is_some());
    }

    #[test]
    fn a_named_order_waits_as_long_as_it_takes() {
        let mut l = Ledger::default();
        said(&mut l, "mở Excel", 0);
        l.call(call("a", "open"), 0);
        let a = l.start().unwrap();
        assert_eq!(said(&mut l, "chọn ô B2", 100).0, Said::More);
        assert!(l.call(call("b", "click B2"), 200).is_empty());
        l.finish(a.no, ok(), true, 60_000);
        assert_eq!(l.start().unwrap().call.key, "click B2");
    }

    #[test]
    fn numbers_need_a_picture_from_after_the_last_change() {
        let mut l = Ledger::default();
        said(&mut l, "bấm chỗ đó", 0);
        l.call(call("a", "open"), 0);
        let a = l.start().unwrap();
        let blind = |id: &str, seen| Call {
            blind: true,
            seen,
            ..call(id, id)
        };
        // Written while something runs.
        assert_eq!(l.call(blind("b", 5), 10)[0].receipt.end, End::Dropped);
        l.finish(a.no, ok(), true, 100);
        assert_eq!(l.call(blind("c", 90), 120)[0].receipt.end, End::Dropped);
        assert!(l.call(blind("d", 110), 130).is_empty());
    }

    #[test]
    fn a_correction_ends_the_old_wish_and_only_that() {
        let mut l = Ledger::default();
        said(&mut l, "gõ về Hà Nội", 0);
        l.call(call("a", "type 1"), 0);
        l.call(call("b", "type 2"), 0);
        let a = l.start().unwrap();
        assert_eq!(l.may(a.no), May::Go);
        l.talking(true);
        assert_eq!(l.may(a.no), May::Hold);
        l.talking(false);
        let (said, dropped) = said(&mut l, "không phải, gõ về Huế", 50);
        assert_eq!((said, dropped.len()), (Said::Fix, 1));
        assert!(matches!(l.may(a.no), May::No(_)));
        // Written before the correction was heard.
        assert_eq!(l.call(call("x", "type 3"), 60)[0].receipt.end, End::Dropped);
        // The new wish may use the same words as the old one.
        assert!(l.call(call("c", "type 1"), 400).is_empty());
        l.finish(a.no, ok(), true, 410);
        assert_eq!(l.start().unwrap().edition, 1);
    }

    #[test]
    fn more_words_do_not_end_anything() {
        let mut l = Ledger::default();
        said(&mut l, "gõ một đoạn", 0);
        l.call(call("a", "x"), 0);
        l.call(call("b", "y"), 0);
        let a = l.start().unwrap();
        for t in ["ừ đúng rồi", "xong thì cho mình biết nhé"] {
            assert!(said(&mut l, t, 10).1.is_empty());
            assert_eq!(l.may(a.no), May::Go, "{t}");
        }
        l.finish(a.no, ok(), true, 20);
        assert_eq!(l.start().unwrap().call.key, "y");
    }

    /// Chatting on does not rename the work.
    #[test]
    fn work_is_called_by_the_request_it_is_for() {
        let mut l = Ledger::default();
        assert_eq!((l.title(), l.asked()), (None, None));
        said(&mut l, "giúp mình gõ một đoạn nhé", 0);
        l.call(call("a", "x"), 0);
        l.call(call("b", "y"), 0);
        let a = l.start().unwrap();
        assert_eq!(l.title().as_deref(), Some("Gõ một đoạn"));
        said(&mut l, "hôm nay trời đẹp quá", 10);
        assert_eq!(l.title().as_deref(), Some("Gõ một đoạn"));
        l.finish(a.no, ok(), true, 20);
        assert_eq!(l.title().as_deref(), Some("Gõ một đoạn"), "the second order waits");
        let b = l.start().unwrap();
        l.finish(b.no, ok(), true, 30);
        assert_eq!(l.title(), None);
        assert_eq!(l.asked().as_deref(), Some("Hôm nay trời đẹp quá"));
    }

    #[test]
    fn after_a_stop_nothing_runs_until_a_new_request() {
        let mut l = Ledger::default();
        said(&mut l, "điền bảng", 0);
        l.call(call("a", "x"), 0);
        l.call(call("b", "y"), 0);
        let a = l.start().unwrap();
        // From the first words, before the sentence is over.
        let r = l.hearing("Thôi dừng", 10).unwrap();
        assert_eq!(r.len(), 1);
        assert!(matches!(l.may(a.no), May::No(_)));
        l.finish(a.no, ok(), true, 20);
        assert_eq!(said(&mut l, "Thôi dừng dừng dừng.", 30).0, Said::Stop);
        assert_eq!(l.call(call("c", "z"), 40)[0].receipt.end, End::Dropped);
        assert!(l.start().is_none());
        said(&mut l, "mở Chrome", 50);
        assert!(l.call(call("d", "z"), 400).is_empty() && l.start().is_some());
    }

    #[test]
    fn two_halves_of_a_sentence_are_one_request() {
        let mut l = Ledger::default();
        l.talking(true);
        l.heard("mở Excel", 0);
        l.heard("mở Excel rồi chọn ô B2", 900);
        assert_eq!(l.request(), (1, 0));
        l.talking(true);
        l.heard("ghi 100", 2000);
        assert_eq!(l.request(), (2, 0));
    }

    #[test]
    fn only_the_same_part_of_the_computer_is_in_the_way() {
        let mut l = Ledger::default();
        said(&mut l, "gõ", 0);
        l.call(call("a", "x"), 0);
        let a = l.start().unwrap();
        l.touched(Scope::Pointer, Scope::Keyboard);
        l.touched(Scope::Keyboard, Scope::Passive);
        assert_eq!(l.may(a.no), May::Go);
        l.touched(Scope::Keyboard, Scope::Keyboard);
        assert!(matches!(l.may(a.no), May::No(w) if w.contains("gõ phím")));
    }

    #[test]
    fn what_leans_on_a_failed_order_is_dropped() {
        let mut l = Ledger::default();
        said(&mut l, "ghi 100 vào B2", 0);
        l.call(call("a", "click B2"), 0);
        let types = Call {
            leans: true,
            ..call("b", "type 100")
        };
        l.call(types, 0);
        l.call(call("c", "open x"), 0);
        let a = l.start().unwrap();
        let bad = Receipt {
            end: End::Failed,
            text: "KHÔNG".into(),
            tried: Tried::default(),
        };
        let r = l.finish(a.no, bad, true, 9);
        assert_eq!((r.len(), r[1].receipt.end), (2, End::Dropped));
        assert_eq!(l.start().unwrap().call.key, "open x");
    }

    #[test]
    fn choosing_a_again_after_b_is_done_again() {
        let mut l = Ledger::default();
        said(&mut l, "so hai ô", 0);
        let choose = |id: &str, key: &str| Call {
            safe: true,
            ..call(id, key)
        };
        for (id, key) in [("a", "A1"), ("b", "B1"), ("c", "A1")] {
            assert!(l.call(choose(id, key), 0).is_empty());
            let o = l.start().unwrap();
            l.finish(o.no, ok(), true, 1);
        }
        assert_eq!(l.call(choose("d", "A1"), 2).len(), 1);
    }

    #[test]
    fn a_forgotten_call_is_told_as_news() {
        let mut l = Ledger::default();
        said(&mut l, "mở Excel", 0);
        l.call(call("a", "x"), 0);
        let a = l.start().unwrap();
        l.forget(&["a".into(), "zzz".into()]);
        let r = l.finish(a.no, ok(), true, 9);
        assert!(r[0].news);
        assert!(l.forgotten.is_empty());
    }
}
