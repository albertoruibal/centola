use eframe::egui::{self, Color32, FontId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    JavaScript,
    TypeScript,
    Python,
    Go,
    C,
    Cpp,
    Java,
    Shell,
    Json,
    Toml,
    Yaml,
    Markdown,
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Base,
    Keyword,
    String,
    Number,
    Comment,
}

#[derive(Debug, Clone, Copy)]
pub struct HighlightPalette {
    pub base: Color32,
    pub keyword: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub diff_add_text: Color32,
    pub diff_add_fill: Color32,
    pub diff_add_word: Color32,
    pub diff_del_text: Color32,
    pub diff_del_fill: Color32,
    pub diff_del_word: Color32,
    pub diff_hunk_text: Color32,
    pub diff_hunk_fill: Color32,
}

impl HighlightPalette {
    pub fn for_visuals(visuals: &egui::Visuals) -> Self {
        if visuals.dark_mode {
            Self {
                base: Color32::from_rgb(214, 219, 230),
                keyword: Color32::from_rgb(198, 148, 246),
                string: Color32::from_rgb(140, 206, 150),
                number: Color32::from_rgb(230, 180, 110),
                comment: Color32::from_rgb(124, 134, 150),
                diff_add_text: Color32::from_rgb(76, 195, 138),
                diff_add_fill: Color32::from_rgba_unmultiplied(76, 195, 138, 34),
                diff_add_word: Color32::from_rgba_unmultiplied(76, 195, 138, 48),
                diff_del_text: Color32::from_rgb(242, 109, 120),
                diff_del_fill: Color32::from_rgba_unmultiplied(242, 109, 120, 38),
                diff_del_word: Color32::from_rgba_unmultiplied(242, 109, 120, 54),
                diff_hunk_text: Color32::from_rgb(106, 162, 255),
                diff_hunk_fill: Color32::TRANSPARENT,
            }
        } else {
            Self {
                base: Color32::from_rgb(40, 44, 52),
                keyword: Color32::from_rgb(121, 62, 178),
                string: Color32::from_rgb(46, 126, 70),
                number: Color32::from_rgb(166, 92, 26),
                comment: Color32::from_rgb(120, 128, 140),
                diff_add_text: Color32::from_rgb(24, 138, 84),
                diff_add_fill: Color32::from_rgba_unmultiplied(31, 157, 99, 28),
                diff_add_word: Color32::from_rgba_unmultiplied(31, 157, 99, 34),
                diff_del_text: Color32::from_rgb(196, 52, 63),
                diff_del_fill: Color32::from_rgba_unmultiplied(214, 69, 80, 28),
                diff_del_word: Color32::from_rgba_unmultiplied(214, 69, 80, 38),
                diff_hunk_text: Color32::from_rgb(38, 139, 210),
                diff_hunk_fill: Color32::TRANSPARENT,
            }
        }
    }

    pub fn for_palette(palette: &crate::theme::Palette) -> Self {
        let conversation = palette.conversation();
        Self {
            base: palette.text,
            keyword: palette.accent,
            string: palette.success,
            number: palette.warning,
            comment: palette.text_faint,
            diff_add_text: conversation.diff_add_text,
            diff_add_fill: conversation.diff_add_fill,
            diff_add_word: conversation.diff_add_word,
            diff_del_text: conversation.diff_del_text,
            diff_del_fill: conversation.diff_del_fill,
            diff_del_word: conversation.diff_del_word,
            diff_hunk_text: conversation.diff_hunk_text,
            diff_hunk_fill: conversation.diff_hunk_fill,
        }
    }

    pub fn for_ui(ui: &egui::Ui) -> Self {
        Self::for_palette(crate::theme::active_palette(ui))
    }

    fn color(self, token: Token) -> Color32 {
        match token {
            Token::Base => self.base,
            Token::Keyword => self.keyword,
            Token::String => self.string,
            Token::Number => self.number,
            Token::Comment => self.comment,
        }
    }
}

pub fn language_for_path(path: &str) -> Language {
    let extension = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "rs" => Language::Rust,
        "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
        "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
        "py" | "pyi" => Language::Python,
        "go" => Language::Go,
        "c" | "h" => Language::C,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Language::Cpp,
        "java" | "kt" | "kts" => Language::Java,
        "sh" | "bash" | "zsh" | "fish" => Language::Shell,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "md" | "markdown" => Language::Markdown,
        _ => Language::Plain,
    }
}

fn keywords(language: Language) -> &'static [&'static str] {
    match language {
        Language::Rust => &[
            "as",
            "async",
            "await",
            "break",
            "const",
            "continue",
            "crate",
            "dyn",
            "else",
            "enum",
            "extern",
            "false",
            "fn",
            "for",
            "if",
            "impl",
            "in",
            "let",
            "loop",
            "match",
            "mod",
            "move",
            "mut",
            "pub",
            "ref",
            "return",
            "self",
            "Self",
            "static",
            "struct",
            "super",
            "trait",
            "true",
            "type",
            "unsafe",
            "use",
            "where",
            "while",
            "macro_rules",
        ],
        Language::JavaScript | Language::TypeScript => &[
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "let",
            "new",
            "null",
            "of",
            "return",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
        ],
        Language::Python => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
            "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
            "True", "try", "while", "with", "yield",
        ],
        Language::Go => &[
            "break",
            "case",
            "chan",
            "const",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "for",
            "func",
            "go",
            "goto",
            "if",
            "import",
            "interface",
            "map",
            "package",
            "range",
            "return",
            "select",
            "struct",
            "switch",
            "type",
            "var",
        ],
        Language::C | Language::Cpp => &[
            "auto",
            "bool",
            "break",
            "case",
            "char",
            "class",
            "const",
            "constexpr",
            "continue",
            "default",
            "delete",
            "do",
            "double",
            "else",
            "enum",
            "extern",
            "false",
            "float",
            "for",
            "if",
            "inline",
            "int",
            "long",
            "namespace",
            "new",
            "nullptr",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "signed",
            "sizeof",
            "static",
            "struct",
            "switch",
            "template",
            "this",
            "throw",
            "true",
            "try",
            "typedef",
            "typename",
            "union",
            "unsigned",
            "using",
            "virtual",
            "void",
            "volatile",
            "while",
        ],
        Language::Java => &[
            "abstract",
            "boolean",
            "break",
            "byte",
            "case",
            "catch",
            "char",
            "class",
            "const",
            "continue",
            "default",
            "do",
            "double",
            "else",
            "enum",
            "extends",
            "false",
            "final",
            "finally",
            "float",
            "for",
            "if",
            "implements",
            "import",
            "instanceof",
            "int",
            "interface",
            "long",
            "native",
            "new",
            "null",
            "package",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "static",
            "super",
            "switch",
            "synchronized",
            "this",
            "throw",
            "throws",
            "true",
            "try",
            "void",
            "volatile",
            "while",
        ],
        Language::Shell => &[
            "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
            "select", "then", "until", "while", "export", "local", "return",
        ],
        Language::Json | Language::Toml | Language::Yaml | Language::Markdown | Language::Plain => {
            &[]
        }
    }
}

fn comment_start(language: Language) -> Option<&'static str> {
    match language {
        Language::Rust
        | Language::JavaScript
        | Language::TypeScript
        | Language::Go
        | Language::C
        | Language::Cpp
        | Language::Java => Some("//"),
        Language::Python | Language::Shell | Language::Toml | Language::Yaml => Some("#"),
        Language::Json | Language::Markdown | Language::Plain => None,
    }
}

fn tokenize(line: &str, language: Language) -> Vec<(&str, Token)> {
    let keywords = keywords(language);
    let comment = comment_start(language);
    let mut tokens = Vec::new();
    let mut rest = line;

    while !rest.is_empty() {
        if let Some(marker) = comment
            && rest.starts_with(marker)
        {
            tokens.push((rest, Token::Comment));
            break;
        }
        if rest.starts_with("/*") {
            tokens.push((rest, Token::Comment));
            break;
        }

        let mut chars = rest.char_indices();
        let (_, first) = chars.next().unwrap();
        if first == '"' || first == '\'' || first == '`' {
            let mut end = rest.len();
            let mut escaped = false;
            for (index, character) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                    continue;
                }
                if character == '\\' {
                    escaped = true;
                    continue;
                }
                if character == first {
                    end = index + character.len_utf8();
                    break;
                }
            }
            tokens.push((&rest[..end], Token::String));
            rest = &rest[end..];
            continue;
        }
        if first.is_ascii_digit() {
            let end = rest
                .char_indices()
                .find(|(_, character)| {
                    !character.is_ascii_alphanumeric()
                        && !matches!(character, '.' | '_' | 'x' | 'X')
                })
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            tokens.push((&rest[..end], Token::Number));
            rest = &rest[end..];
            continue;
        }
        if first.is_alphabetic() || first == '_' {
            let end = rest
                .char_indices()
                .find(|(_, character)| !character.is_alphanumeric() && *character != '_')
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let token = if keywords.contains(&word) {
                Token::Keyword
            } else {
                Token::Base
            };
            tokens.push((word, token));
            rest = &rest[end..];
            continue;
        }

        let mut end = first.len_utf8();
        if let Some((next_index, _)) = rest[end..].char_indices().next() {
            end += next_index;
        } else {
            end = rest.len();
        }
        tokens.push((&rest[..end], Token::Base));
        rest = &rest[end..];
    }

    tokens
}

pub fn append_highlighted(
    job: &mut egui::text::LayoutJob,
    text: &str,
    language: Language,
    font_id: &FontId,
    palette: HighlightPalette,
    base_color: Color32,
) {
    append_highlighted_with_background(
        job,
        text,
        language,
        font_id,
        palette,
        base_color,
        Color32::TRANSPARENT,
    );
}

pub fn append_highlighted_with_background(
    job: &mut egui::text::LayoutJob,
    text: &str,
    language: Language,
    font_id: &FontId,
    palette: HighlightPalette,
    base_color: Color32,
    background: Color32,
) {
    for (token, kind) in tokenize(text, language) {
        let color = match kind {
            Token::Base => base_color,
            other => palette.color(other),
        };
        job.append(
            token,
            0.0,
            egui::TextFormat {
                font_id: font_id.clone(),
                color,
                background,
                ..Default::default()
            },
        );
    }
}

pub fn language_label(path: &str) -> &'static str {
    match language_for_path(path) {
        Language::Rust => "Rust",
        Language::JavaScript => "JavaScript",
        Language::TypeScript => "TypeScript",
        Language::Python => "Python",
        Language::Go => "Go",
        Language::C => "C",
        Language::Cpp => "C++",
        Language::Java => "Java",
        Language::Shell => "Shell",
        Language::Json => "JSON",
        Language::Toml => "TOML",
        Language::Yaml => "YAML",
        Language::Markdown => "Markdown",
        Language::Plain => "Text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str, language: Language) -> Vec<(String, Token)> {
        tokenize(line, language)
            .into_iter()
            .map(|(text, token)| (text.to_owned(), token))
            .collect()
    }

    #[test]
    fn detects_languages_from_extensions() {
        assert_eq!(language_for_path("src/main.rs"), Language::Rust);
        assert_eq!(language_for_path("ui/app.tsx"), Language::TypeScript);
        assert_eq!(language_for_path("script.py"), Language::Python);
        assert_eq!(language_for_path("Makefile"), Language::Plain);
    }

    #[test]
    fn highlights_rust_keywords_strings_and_comments() {
        let tokens = kinds("pub fn main() { let x = \"hi\"; } // note", Language::Rust);
        assert!(
            tokens
                .iter()
                .any(|(text, kind)| text == "pub" && *kind == Token::Keyword)
        );
        assert!(
            tokens
                .iter()
                .any(|(text, kind)| text == "\"hi\"" && *kind == Token::String)
        );
        assert!(
            tokens
                .iter()
                .any(|(text, kind)| text == "// note" && *kind == Token::Comment)
        );
    }

    #[test]
    fn hash_is_a_comment_only_for_hash_languages() {
        let python = kinds("# comment", Language::Python);
        assert_eq!(python, vec![("# comment".to_owned(), Token::Comment)]);
        let markdown = kinds("# heading", Language::Markdown);
        assert!(!markdown.iter().any(|(_, kind)| *kind == Token::Comment));
    }

    #[test]
    fn numbers_are_tokenized() {
        let tokens = kinds("let answer = 42;", Language::Rust);
        assert!(
            tokens
                .iter()
                .any(|(text, kind)| text == "42" && *kind == Token::Number)
        );
    }
}
