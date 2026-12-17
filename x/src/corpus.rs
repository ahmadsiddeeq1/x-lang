//! `x corpus`: training data for a model that writes X, made from apps that pass `x check`. X calls no AI service:
//! this only writes a file, in the JSON-lines chat form that common fine-tuning tools read. Each record gives an
//! app's outline (what `x outline` prints) and the first line of one of its top-level blocks, and asks for the
//! whole block as it is written, comments included. The model learns X's forms in the context of an app's names.

use crate::lexer;
use serde_json::json;

pub struct App<'a> {
    pub name: String,
    pub sources: &'a [(String, String)],
    pub outline: String,
}

const SYSTEM: &str = "You write X, the language that `x docs` describes: one program for an app's data, API, admin panel, screens and jobs. Answer with X code only, as it goes in the file.";

fn trailing(l: &str) -> bool {
    let t = l.trim();
    t.is_empty() || t == "#" || t.starts_with("# ")
}

/// The app's records, one JSON line each: a block is its lines up to the next top-level block, without the blank
/// and comment lines at its end (those belong to the next one).
pub fn records(app: &App) -> Vec<String> {
    let mut out = Vec::new();
    for (fi, (file, text)) in app.sources.iter().enumerate() {
        let mut diags = Vec::new();
        let tree = lexer::read_tree(text, fi, file, &mut diags);
        let lines: Vec<&str> = text.lines().collect();
        for (i, n) in tree.iter().enumerate() {
            let start = n.line as usize;
            let end = tree.get(i + 1).map_or(lines.len(), |m| (m.line as usize).saturating_sub(1));
            let Some(block) = lines.get(start.saturating_sub(1)..end.max(start.saturating_sub(1))) else { continue };
            let mut block = block.to_vec();
            while block.last().map_or(false, |l| trailing(l)) {
                block.pop();
            }
            let Some(first) = block.first() else { continue };
            let user = format!(
                "App `{}`. Its outline (names and signatures):\n\n{}\nWrite the block of {} that starts with:\n{}",
                app.name, app.outline, file, first
            );
            let rec = json!({
                "messages": [
                    {"role": "system", "content": SYSTEM},
                    {"role": "user", "content": user},
                    {"role": "assistant", "content": block.join("\n")},
                ],
                "meta": {"app": app.name, "file": file, "line": start},
            });
            out.push(rec.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_end_before_the_next_one() {
        let src = vec![(
            "src/app.x".to_string(),
            "# the app\napp notes\n  db sqlite\n\n# notes\nmodel Note\n  text text\n  # the owner\n  user User\n\nenum Kind\n  a\n  b\n".to_string(),
        )];
        let app = App { name: "notes".into(), sources: &src, outline: "model Note: text text\n".into() };
        let r = records(&app);
        assert_eq!(r.len(), 3);
        let answers: Vec<String> = r.iter().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["messages"][2]["content"].as_str().unwrap().to_string()).collect();
        assert_eq!(answers[0], "app notes\n  db sqlite");
        assert_eq!(answers[1], "model Note\n  text text\n  # the owner\n  user User");
        assert_eq!(answers[2], "enum Kind\n  a\n  b");
        let first: serde_json::Value = serde_json::from_str(&r[1]).unwrap();
        assert!(first["messages"][1]["content"].as_str().unwrap().ends_with("starts with:\nmodel Note"));
        assert_eq!(first["meta"]["line"], 6);
    }
}
