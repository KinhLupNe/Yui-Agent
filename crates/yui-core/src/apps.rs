//! `open "..."` (design 4.1 step A): decide what to hand to ShellExecute.
//! A URL or a path opens as is; an app name is looked up among the Start
//! menu shortcuts (Vietnamese names of common apps first), else handed to
//! ShellExecute as a command (App Paths: chrome, notepad, calc...).

use crate::fastpath::fold;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// A URL or a URI scheme (ms-settings:).
    Url(String),
    /// A file or folder path.
    Path(String),
    /// A Start menu shortcut (its path).
    Shortcut(String),
    /// A command name for ShellExecute (App Paths, PATH).
    Command(String),
}

/// Vietnamese names of common Windows apps, and short English ones.
const ALIASES: &[(&[&str], &str)] = &[
    (&["may tinh", "calculator", "may tinh bo tui"], "calc"),
    (&["so tay", "ghi chu", "notepad"], "notepad"),
    (&["trinh duyet", "browser", "web"], "https://www.google.com"),
    (&["cai dat", "settings", "thiet lap"], "ms-settings:"),
    (
        &[
            "thu muc",
            "file explorer",
            "explorer",
            "quan ly file",
            "may tinh cua toi",
            "this pc",
        ],
        "explorer",
    ),
    (&["downloads", "download", "tai ve", "tai xuong"], "shell:Downloads"),
    (&["documents", "tai lieu"], "shell:Personal"),
    (&["desktop", "man hinh nen"], "shell:Desktop"),
    (&["pictures", "anh", "hinh anh"], "shell:My Pictures"),
    (&["music", "nhac"], "shell:My Music"),
    (&["videos", "video"], "shell:My Video"),
    (&["paint", "ve"], "mspaint"),
    (&["terminal", "dong lenh"], "wt"),
    (&["task manager", "quan ly tac vu"], "taskmgr"),
    (&["edge"], "msedge"),
    (&["chrome", "google chrome"], "chrome"),
    (&["word"], "winword"),
    (&["excel"], "excel"),
    (&["powerpoint"], "powerpnt"),
    (&["vs code", "vscode", "visual studio code"], "code"),
];

/// Well-known sites, opened in the browser when no installed app has the
/// name ("mở youtube").
const SITES: &[(&[&str], &str)] = &[
    (&["youtube", "yt"], "https://www.youtube.com"),
    (&["facebook", "fb"], "https://www.facebook.com"),
    (&["messenger"], "https://www.messenger.com"),
    (&["gmail", "mail", "email", "thu dien tu"], "https://mail.google.com"),
    (&["google"], "https://www.google.com"),
    (&["google drive", "drive"], "https://drive.google.com"),
    (&["google maps", "maps", "ban do"], "https://maps.google.com"),
    (&["google docs", "docs"], "https://docs.google.com"),
    (&["google sheets", "sheets"], "https://sheets.google.com"),
    (&["tiktok"], "https://www.tiktok.com"),
    (&["instagram"], "https://www.instagram.com"),
    (&["twitter", "x"], "https://x.com"),
    (&["github"], "https://github.com"),
    (&["chatgpt"], "https://chatgpt.com"),
    (&["claude"], "https://claude.ai"),
    (&["gemini"], "https://gemini.google.com"),
    (&["zalo"], "https://chat.zalo.me"),
    (&["shopee"], "https://shopee.vn"),
    (&["netflix"], "https://www.netflix.com"),
    (&["spotify"], "https://open.spotify.com"),
    (&["vnexpress"], "https://vnexpress.net"),
];

fn is_url(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.contains("://")
        || l.starts_with("www.")
        || l.starts_with("ms-settings:")
        || l.starts_with("mailto:")
        || l.starts_with("shell:")
}

fn looks_like_path(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 2 && b[1] == b':') || s.starts_with("\\\\") || s.starts_with('%')
}

/// A bare domain such as "vnexpress.net" (one word with a dot and a known TLD).
fn is_domain(s: &str) -> bool {
    !s.contains(' ')
        && [".com", ".net", ".vn", ".org", ".io", ".dev", ".app", ".edu", ".gov"]
            .iter()
            .any(|t| s.to_ascii_lowercase().ends_with(t) || s.to_ascii_lowercase().contains(&format!("{t}/")))
}

/// Pick how to open `what`. `shortcuts` are (file stem, path) of Start
/// menu `.lnk` files.
pub fn resolve(what: &str, shortcuts: &[(String, String)]) -> Launch {
    let w = what.trim();
    if is_url(w) {
        let url = if w.to_ascii_lowercase().starts_with("www.") {
            format!("https://{w}")
        } else {
            w.to_string()
        };
        return Launch::Url(url);
    }
    if looks_like_path(w) {
        return Launch::Path(w.to_string());
    }
    if is_domain(w) {
        return Launch::Url(format!("https://{w}"));
    }
    let f = fold(w);
    // A shortcut whose name matches exactly, then one that starts with it,
    // then one that contains it (shortest name wins: "Zalo" over "Zalo PC Updater").
    let named: Vec<(String, &String)> = shortcuts.iter().map(|(n, p)| (fold(n), p)).collect();
    let best = |pred: &dyn Fn(&str) -> bool| {
        named
            .iter()
            .filter(|(n, _)| pred(n))
            .filter(|(n, _)| !n.contains("uninstall") && !n.contains("go cai dat"))
            .min_by_key(|(n, _)| n.len())
            .map(|(_, p)| Launch::Shortcut((*p).clone()))
    };
    for (names, target) in ALIASES {
        if names.contains(&f.as_str()) {
            if is_url(target) {
                return Launch::Url(target.to_string());
            }
            if let Some(l) = best(&|n: &str| n == *target) {
                return l;
            }
            return Launch::Command(target.to_string());
        }
    }
    if let Some(l) = best(&|n: &str| n == f) {
        return l;
    }
    if let Some(l) = best(&|n: &str| n.starts_with(&f)) {
        return l;
    }
    if f.len() >= 3
        && let Some(l) = best(&|n: &str| n.contains(&f))
    {
        return l;
    }
    let site = f.strip_prefix("trang ").unwrap_or(&f);
    if let Some((_, url)) = SITES.iter().find(|(names, _)| names.contains(&site)) {
        return Launch::Url(url.to_string());
    }
    Launch::Command(w.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lnks() -> Vec<(String, String)> {
        [
            ("Zalo", r"C:\Start\Zalo.lnk"),
            ("Zalo PC Updater", r"C:\Start\Zalo PC Updater.lnk"),
            ("Google Chrome", r"C:\Start\Google Chrome.lnk"),
            ("Microsoft Teams", r"C:\Start\Microsoft Teams.lnk"),
            ("Uninstall Zalo", r"C:\Start\Uninstall Zalo.lnk"),
            ("Máy tính Casio", r"C:\Start\Casio.lnk"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
    }

    #[test]
    fn urls_paths_and_domains() {
        assert_eq!(
            resolve("https://vnexpress.net", &[]),
            Launch::Url("https://vnexpress.net".into())
        );
        assert_eq!(
            resolve("www.google.com", &[]),
            Launch::Url("https://www.google.com".into())
        );
        assert_eq!(
            resolve("vnexpress.net", &[]),
            Launch::Url("https://vnexpress.net".into())
        );
        assert_eq!(
            resolve("ms-settings:display", &[]),
            Launch::Url("ms-settings:display".into())
        );
        assert_eq!(resolve(r"D:\Project", &[]), Launch::Path(r"D:\Project".into()));
        assert_eq!(resolve("%USERPROFILE%", &[]), Launch::Path("%USERPROFILE%".into()));
    }

    #[test]
    fn known_folders() {
        assert_eq!(resolve("Downloads", &[]), Launch::Url("shell:Downloads".into()));
        assert_eq!(resolve("YouTube", &[]), Launch::Url("https://www.youtube.com".into()));
        assert_eq!(
            resolve("trang facebook", &[]),
            Launch::Url("https://www.facebook.com".into())
        );
        // An installed app wins over the site.
        let zalo = vec![("Zalo".to_string(), "C:\\z.lnk".to_string())];
        assert_eq!(resolve("zalo", &zalo), Launch::Shortcut("C:\\z.lnk".into()));
        assert_eq!(resolve("tài liệu", &[]), Launch::Url("shell:Personal".into()));
        assert_eq!(resolve("thư mục", &[]), Launch::Command("explorer".into()));
    }

    #[test]
    fn shortcuts_by_name() {
        let l = lnks();
        assert_eq!(resolve("zalo", &l), Launch::Shortcut(r"C:\Start\Zalo.lnk".into()));
        assert_eq!(
            resolve("Teams", &l),
            Launch::Shortcut(r"C:\Start\Microsoft Teams.lnk".into())
        );
        assert_eq!(
            resolve("google", &l),
            Launch::Shortcut(r"C:\Start\Google Chrome.lnk".into())
        );
        assert_eq!(resolve("Spotify", &l), Launch::Url("https://open.spotify.com".into()));
        assert_eq!(resolve("Foobar2000", &l), Launch::Command("Foobar2000".into()));
    }

    #[test]
    fn vietnamese_aliases() {
        assert_eq!(
            resolve("máy tính", &lnks()),
            Launch::Command("calc".into()),
            "the alias beats a fuzzy shortcut"
        );
        assert_eq!(resolve("Cài đặt", &[]), Launch::Url("ms-settings:".into()));
        assert_eq!(
            resolve("trình duyệt", &[]),
            Launch::Url("https://www.google.com".into())
        );
        assert_eq!(resolve("Chrome", &lnks()), Launch::Command("chrome".into()));
    }
}
