//! Start's file results (the Alle and Bestanden tabs) from the index Alles keeps: index.search, which winp-panel
//! answers from the index Alles last saved (host/src/services/index/snapshot.rs). Pure logic: what Start asks and
//! what each answer means.
//!
//! Start asks in Alles's own language (ext:pdf, *.mp4, size:>10mb), with the newest file on top (Robin: if I search
//! pdf, I want the most recent one on top). A word that is a dot and a name, ".mp4" or ".bashrc", finds the names
//! that end with it and the dot names that start with it; only then do hidden dot names count (Windows hides them,
//! and so does Start for every other search).
use super::data::FileItem;
use serde_json::{Value, json};

/// The channel of Start's file searches: a newer query cancels the one still running (engine.rs qkey).
pub const CHANNEL: &str = "start";

/// How many results Start asks for: the Bestanden tab shows them all, Alle the first few.
pub const LIMIT: usize = 30;

/// A word that is a dot and a name, with no Alles syntax in it: ".mp4", ".tar.gz", ".bashrc".
fn dotted(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('.') else { return false };
    rest.chars().any(|c| c != '.') && !rest.contains(|c: char| "*?|\"<>:!/\\".contains(c))
}

/// The query Alles gets for `q` (trimmed): as typed, with each dotted word as "*.mp4 | .mp4*" (a name that ends with
/// it, or one that starts with it); and whether there was one (then dot names count). A quoted phrase stays as it is.
pub fn query(q: &str) -> (String, bool) {
    if q.contains('"') || !q.split_whitespace().any(dotted) {
        return (q.to_owned(), false);
    }
    let words: Vec<String> = q.split_whitespace().map(|w| if dotted(w) { format!("*{w} | {w}*") } else { w.to_owned() }).collect();
    (words.join(" "), true)
}

/// index.search's arguments for `q` (trimmed, not empty): the newest first.
pub fn args(q: &str) -> Value {
    let (query, dot_names) = query(q);
    json!({
        "query": query,
        "limit": LIMIT,
        "offset": 0,
        "sort": "modified",
        "desc": true,
        "filter": "all",
        "dotNames": dot_names,
        "channel": CHANNEL,
    })
}

/// Why there are no results from Alles's index.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// Alles never saved an index (it builds one on its first start).
    NoIndex,
    /// Alles's query language does not understand the query: its own message.
    BadQuery(String),
    /// Anything else: its message.
    Failed(String),
}

/// index.search's answer, for the tabs.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Found(Vec<FileItem>),
    Problem(Problem),
    /// A newer query on the channel took over: its answer follows.
    Cancelled,
}

pub fn answer(result: Result<Value, (String, String)>) -> Answer {
    match result {
        Ok(v) => Answer::Found(v["items"].as_array().map(|a| a.iter().filter_map(FileItem::from_json).collect()).unwrap_or_default()),
        Err((code, message)) => match code.as_str() {
            "cancelled" => Answer::Cancelled,
            "index_unavailable" => Answer::Problem(Problem::NoIndex),
            "bad_query" | "bad_regex" => Answer::Problem(Problem::BadQuery(message)),
            _ => Answer::Problem(Problem::Failed(message)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_asks_in_alles_language_with_the_newest_first() {
        let a = args("verslag ext:pdf");
        assert_eq!(a["query"], "verslag ext:pdf");
        assert_eq!((a["sort"].as_str(), a["desc"].as_bool()), (Some("modified"), Some(true)));
        assert_eq!((a["limit"].as_u64(), a["dotNames"].as_bool(), a["channel"].as_str()), (Some(30), Some(false), Some("start")));
        assert_eq!(args("pdf")["query"], "pdf", "a bare extension is a word: every name with pdf in it");
    }

    #[test]
    fn a_dot_word_is_an_extension_or_a_dot_name() {
        assert_eq!(query(".mp4"), ("*.mp4 | .mp4*".to_owned(), true));
        assert_eq!(query(".bashrc"), ("*.bashrc | .bashrc*".to_owned(), true));
        assert_eq!(query("vakantie .tar.gz"), ("vakantie *.tar.gz | .tar.gz*".to_owned(), true));
        assert_eq!(args(".config")["dotNames"], true);
        // Alles syntax, a lone dot and a quoted phrase stay as typed
        for q in ["*.mp4", "ext:mp4", ".", "..", "./foo", "\"mijn .mp4\"", "a.mp4", ".mp4|.mkv"] {
            assert_eq!(query(q), (q.to_owned(), false), "{q}");
        }
    }

    #[test]
    fn each_answer_has_its_meaning() {
        let found = answer(Ok(json!({"total": 1, "items": [{"path": "/home/r/a.pdf", "name": "a.pdf", "isDir": false}]})));
        let Answer::Found(items) = found else { panic!("found") };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "a.pdf");
        let err = |code: &str| answer(Err((code.to_owned(), "msg".to_owned())));
        assert_eq!(err("cancelled"), Answer::Cancelled);
        assert_eq!(err("index_unavailable"), Answer::Problem(Problem::NoIndex));
        assert_eq!(err("bad_query"), Answer::Problem(Problem::BadQuery("msg".into())));
        assert_eq!(err("bad_regex"), Answer::Problem(Problem::BadQuery("msg".into())));
        assert_eq!(err("index_error"), Answer::Problem(Problem::Failed("msg".into())));
    }
}
