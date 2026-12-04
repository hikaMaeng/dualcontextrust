use regex::Regex;
use std::sync::OnceLock;

pub(super) struct Rules {
    pub name: &'static str,
    extensions: &'static [&'static str],
    pub symbols: Vec<(&'static str, Regex)>,
    imports: Vec<(Regex, &'static str)>,
}

impl Rules {
    fn new(
        name: &'static str,
        extensions: &'static [&'static str],
        symbols: &[(&'static str, &str)],
        imports: &[(&str, &'static str)],
    ) -> Self {
        Self {
            name,
            extensions,
            symbols: symbols
                .iter()
                .map(|&(kind, rule)| (kind, compile(rule)))
                .collect(),
            imports: imports
                .iter()
                .map(|&(rule, prefix)| (compile(rule), prefix))
                .collect(),
        }
    }
}

fn compile(rule: &str) -> Regex {
    Regex::new(rule).unwrap_or_else(|err| panic!("invalid code index rule {rule}: {err}"))
}

pub(super) fn of(file: &str) -> Option<&'static Rules> {
    let (_, ext) = file.rsplit_once('.')?;
    static LANGUAGES: OnceLock<Vec<Rules>> = OnceLock::new();
    LANGUAGES.get_or_init(rules).iter().find(|language| {
        language
            .extensions
            .iter()
            .any(|extension| extension.eq_ignore_ascii_case(ext))
    })
}

const TS_JS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts"];
const C_FAMILY: &[&str] = &["c", "h", "cc", "cpp", "cxx", "hpp", "hh"];
pub(super) const EXTENSIONS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "py", "pyi", "rb", "php", "go", "rs",
    "java", "kt", "kts", "scala", "cs", "swift", "c", "h", "cc", "cpp", "cxx", "hpp", "hh",
];

fn rules() -> Vec<Rules> {
    let js_id = r"[A-Za-z_$][\w$]*";
    let modifiers = r"(?:(?:public|private|protected|internal|static|final|abstract|sealed|open|data|partial|override|virtual|async|export|default|pub|unsafe|const|readonly|inline|extern)\s+)*";
    let jvm = format!(r"^\s*{modifiers}(?:class|interface|enum|record|object|trait)\s+(\w+)");
    let sharp = format!(r"^\s*{modifiers}(?:class|interface|enum|struct|record)\s+(\w+)");
    vec![
        Rules::new(
            "typescript",
            TS_JS,
            &[
                (
                    "function",
                    &format!(
                        r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*({js_id})"
                    ),
                ),
                (
                    "class",
                    &format!(r"^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?class\s+({js_id})"),
                ),
                (
                    "interface",
                    &format!(r"^\s*(?:export\s+)?interface\s+({js_id})"),
                ),
                (
                    "type",
                    &format!(r"^\s*(?:export\s+)?type\s+({js_id})\s*[=<]"),
                ),
                (
                    "enum",
                    &format!(r"^\s*(?:export\s+)?(?:const\s+)?enum\s+({js_id})"),
                ),
                (
                    "function",
                    &format!(
                        r"^\s*(?:export\s+)?const\s+({js_id})\s*(?::[^=]+)?=\s*(?:async\s*)?(?:\([^)]*\)|{js_id})\s*(?::[^=]+)?=>"
                    ),
                ),
                (
                    "method",
                    &format!(
                        r"^\s{{2,}}(?:(?:public|private|protected|static|async|readonly|override)\s+)*({js_id})\s*(?:<[^>]*>)?\([^)]*\)\s*(?::[^{{]+)?\{{\s*$"
                    ),
                ),
            ],
            &[
                (r#"\bfrom\s+['"]([^'"\r\n]+)['"]"#, ""),
                (r#"\brequire\(\s*['"]([^'"\r\n]+)['"]\s*\)"#, ""),
                (r#"(?m)^[^\S\r\n]*import\s+['"]([^'"\r\n]+)['"]"#, ""),
                (r#"\bimport\(\s*['"]([^'"\r\n]+)['"]\s*\)"#, ""),
            ],
        ),
        Rules::new(
            "python",
            &["py", "pyi"],
            &[
                ("function", r"^\s*(?:async\s+)?def\s+(\w+)"),
                ("class", r"^\s*class\s+(\w+)"),
            ],
            &[
                (r"(?m)^[^\S\r\n]*from[^\S\r\n]+([.\w]+)[^\S\r\n]+import", ""),
                (r"(?m)^[^\S\r\n]*import[^\S\r\n]+([\w.]+)", ""),
            ],
        ),
        Rules::new(
            "go",
            &["go"],
            &[
                ("function", r"^func\s+(?:\([^)]*\)\s*)?(\w+)"),
                ("struct", r"^type\s+(\w+)\s+struct\b"),
                ("interface", r"^type\s+(\w+)\s+interface\b"),
                ("type", r"^type\s+(\w+)\s+[^\s=({]"),
            ],
            &[(
                r#"(?m)^[^\S\r\n]*import[^\S\r\n]+(?:\w+[^\S\r\n]+)?"([^"\r\n]+)""#,
                "",
            )],
        ),
        Rules::new(
            "java",
            &["java"],
            &[
                ("class", &jvm),
                (
                    "method",
                    r"^\s+(?:(?:public|private|protected|static|final|abstract|synchronized|default)\s+)+[\w<>\[\],.? ]+\s+(\w+)\s*\([^;]*$",
                ),
            ],
            &[(
                r"(?m)^[^\S\r\n]*import[^\S\r\n]+(?:static[^\S\r\n]+)?([\w.]+)",
                "",
            )],
        ),
        Rules::new(
            "kotlin",
            &["kt", "kts", "scala"],
            &[
                ("class", &jvm),
                (
                    "function",
                    r"^\s*(?:(?:public|private|protected|internal|override|open|suspend|inline|abstract)\s+)*(?:fun|def)\s+(?:<[^>]+>\s*)?(?:[\w.]+\.)?(\w+)\s*[(\[]",
                ),
            ],
            &[(r"(?m)^[^\S\r\n]*import[^\S\r\n]+([\w.]+)", "")],
        ),
        Rules::new(
            "csharp",
            &["cs"],
            &[
                ("class", &sharp),
                (
                    "method",
                    r"^\s+(?:(?:public|private|protected|internal|static|virtual|override|abstract|async|sealed)\s+)+[\w<>\[\],.? ]+\s+(\w+)\s*\([^;]*$",
                ),
            ],
            &[(
                r"(?m)^[^\S\r\n]*using[^\S\r\n]+(?:static[^\S\r\n]+)?([\w.]+)[^\S\r\n]*;",
                "",
            )],
        ),
        Rules::new(
            "rust",
            &["rs"],
            &[
                (
                    "function",
                    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:const\s+)?fn\s+(\w+)",
                ),
                ("struct", r"^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+(\w+)"),
                ("enum", r"^\s*(?:pub(?:\([^)]*\))?\s+)?enum\s+(\w+)"),
                ("trait", r"^\s*(?:pub(?:\([^)]*\))?\s+)?trait\s+(\w+)"),
                ("module", r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)"),
            ],
            &[(
                r"(?m)^[^\S\r\n]*(?:pub[^\S\r\n]+)?use[^\S\r\n]+([\w:]+)",
                "",
            )],
        ),
        Rules::new(
            "c",
            C_FAMILY,
            &[
                (
                    "struct",
                    r"^\s*(?:typedef\s+)?(?:struct|class|union)\s+(\w+)\s*(?:[:{]|$)",
                ),
                (
                    "enum",
                    r"^\s*(?:typedef\s+)?enum\s+(?:class\s+)?(\w+)\s*(?:[:{]|$)",
                ),
                (
                    "function",
                    r"^[A-Za-z_][\w\s*&:<>,~]*?[\s*&]+(?:\w+::)*(~?\w+)\s*\([^;]*\)\s*(?:const\s*)?(?:noexcept\s*)?\{?\s*$",
                ),
            ],
            &[(
                r#"(?m)^[^\S\r\n]*#[^\S\r\n]*include[^\S\r\n]+"([^"\r\n]+)""#,
                "./",
            )],
        ),
        Rules::new(
            "ruby",
            &["rb"],
            &[
                ("function", r"^\s*def\s+(?:self\.)?(\w+[?!]?)"),
                ("class", r"^\s*class\s+(\w+)"),
                ("module", r"^\s*module\s+(\w+)"),
            ],
            &[
                (
                    r#"(?m)^[^\S\r\n]*require_relative[^\S\r\n]+['"]([^'"\r\n]+)['"]"#,
                    "./",
                ),
                (
                    r#"(?m)^[^\S\r\n]*require[^\S\r\n]+['"]([^'"\r\n]+)['"]"#,
                    "",
                ),
            ],
        ),
        Rules::new(
            "php",
            &["php"],
            &[
                (
                    "function",
                    r"^\s*(?:(?:public|private|protected|static|final|abstract)\s+)*function\s+&?(\w+)",
                ),
                (
                    "class",
                    r"^\s*(?:(?:abstract|final)\s+)*(?:class|interface|trait)\s+(\w+)",
                ),
            ],
            &[(r"(?m)^[^\S\r\n]*use[^\S\r\n]+([\w\\]+)", "")],
        ),
        Rules::new(
            "swift",
            &["swift"],
            &[
                (
                    "function",
                    r"^\s*(?:(?:public|private|internal|fileprivate|open|static|override|final|mutating)\s+)*func\s+(\w+)",
                ),
                (
                    "class",
                    r"^\s*(?:(?:public|private|internal|fileprivate|open|final)\s+)*(?:class|struct|enum|protocol|actor)\s+(\w+)",
                ),
            ],
            &[(r"(?m)^[^\S\r\n]*import[^\S\r\n]+(\w+)", "")],
        ),
        Rules::new("doc", &["md", "markdown", "rst", "txt"], &[], &[]),
    ]
}

pub(super) fn imports(language: &Rules, text: &str) -> Vec<String> {
    if language.imports.is_empty() {
        return Vec::new();
    }
    let clean = text
        .lines()
        .map(|line| if line.len() > 4000 { "#" } else { line })
        .collect::<Vec<_>>()
        .join("\n");
    let mut found = language
        .imports
        .iter()
        .flat_map(|(regex, prefix)| {
            regex
                .captures_iter(&clean)
                .filter_map(|captures| captures.get(1))
                .map(move |value| {
                    let spec = value.as_str();
                    if language.name == "php" {
                        spec.replace('\\', ".")
                    } else {
                        format!("{prefix}{spec}")
                    }
                })
        })
        .take(300)
        .collect::<Vec<_>>();
    if language.name == "go" {
        static GO_BLOCK: OnceLock<Regex> = OnceLock::new();
        static GO_SPEC: OnceLock<Regex> = OnceLock::new();
        let block = GO_BLOCK.get_or_init(|| compile(r"(?ms)^import[^\S\r\n]*\((.*?)^\)"));
        let spec = GO_SPEC.get_or_init(|| compile(r#""([^"\r\n]+)""#));
        found.extend(
            block
                .captures_iter(&clean)
                .filter_map(|matches| matches.get(1))
                .flat_map(|body| spec.captures_iter(body.as_str()))
                .filter_map(|m| m.get(1))
                .take(300usize.saturating_sub(found.len()))
                .map(|s| s.as_str().to_owned()),
        );
    }
    found
}
