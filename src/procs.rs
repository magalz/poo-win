//! Running processes, used to keep poo away from builds in flight.
//!
//! Every process carries its name and working directory. Build tools (and interpreters that
//! may be running one: node, python, ruby, java, shells) also carry what their arguments say:
//! the tool really running (`node .../vite.js` is vite), the folders it works on (cwd, `-C`,
//! `--manifest-path`...), every path it names, and whether it names where it writes.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// What a build's arguments say about where it writes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Pin {
    /// Unknown: it may write anywhere near where it works.
    #[default]
    None,
    /// A compiler or linker named every output (`-o`, `-output-file-map`).
    All,
    /// An orchestrator named where items of these rules go (`-derivedDataPath`,
    /// `--target-dir`). Other outputs, set by the project itself, are still unknown.
    Rules(&'static [&'static str]),
}

#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub pid: i32,
    /// The executable's name, as macOS or /proc reports it.
    pub name: String,
    pub cwd: PathBuf,
    /// The tool this process runs: its name, or for an interpreter the script or main class
    /// it runs (`node .../npm-cli.js` is npm, `java ...GradleDaemon` is gradle).
    pub tool: String,
    /// Folders the tool works on: cwd plus the ones its flags point at (`make -C x`,
    /// `cargo --manifest-path x/Cargo.toml`, `xcodebuild -project x/A.xcodeproj`).
    pub dirs: Vec<PathBuf>,
    /// Paths named in the arguments (and response files), resolved against cwd.
    pub paths: BTreeSet<PathBuf>,
    /// Where the tool said it writes.
    pub pin: Pin,
    /// The arguments (and any response files) were read. Without them poo knows only the
    /// name and cwd, and treats the build as using its whole checkout.
    pub args_known: bool,
    /// The program file it runs, when the system says (a real path, symlinks resolved).
    pub exe: Option<PathBuf>,
}

impl Proc {
    /// A process with nothing but a name and cwd, as when its arguments cannot be read.
    pub fn bare(pid: i32, name: &str, cwd: &Path) -> Proc {
        Proc { pid, name: name.into(), cwd: cwd.into(), tool: resolve_tool(name, &[]), dirs: vec![cwd.into()], ..Default::default() }
    }

    /// Build a process from its arguments (argv[0] included) and the env vars that matter.
    pub fn with_args(pid: i32, name: &str, cwd: &Path, args: &[String], env: &[(String, String)]) -> Proc {
        let tool = resolve_tool(name, args);
        let mut p = Proc::bare(pid, name, cwd);
        let a = parse_args(&tool, args, cwd);
        p.paths = a.paths;
        p.pin = a.pin;
        p.args_known = !args.is_empty() && a.complete;
        for d in a.dirs {
            if !p.dirs.contains(&d) {
                p.dirs.push(d);
            }
        }
        if matches!(tool.as_str(), "cargo" | "cargo-nextest") {
            for (k, v) in env {
                if (k.eq_ignore_ascii_case("CARGO_TARGET_DIR") || k.eq_ignore_ascii_case("CARGO_BUILD_TARGET_DIR")) && !v.is_empty() {
                    add_path(&mut p.paths, v, cwd, true);
                    p.pin = Pin::Rules(CARGO_PIN);
                }
            }
        }
        p.tool = tool;
        p
    }

    /// Whether any folder this process works on is inside `path`.
    pub fn works_in(&self, path: &Path) -> bool {
        self.dirs.iter().any(|d| path_starts_with(d, path))
    }

    /// Whether the arguments name a path inside `path`.
    pub fn names(&self, path: &Path) -> bool {
        self.paths.iter().any(|x| path_starts_with(x, path))
    }

    /// Whether the tool said where items of `rule` go, so one it did not name is not its own.
    pub fn pins(&self, rule: &str) -> bool {
        match self.pin {
            Pin::None => false,
            Pin::All => true,
            Pin::Rules(r) => r.contains(&rule),
        }
    }
}

/// Build tools: a project where one of these runs is hot, and cleaning it would break a build.
/// Stacks in rules can name more (`[[stack]] tools`).
pub const BUILD_TOOLS: &[&str] = &[
    "xcodebuild", "swift-build", "swift-frontend", "swift-test", "swift-driver", "swiftc",
    "cargo", "rustc", "clippy-driver", "cargo-nextest", "clang", "clang++", "cc", "c++", "ld",
    "ld64", "lld", "gradlew", "mvn", "make", "gmake", "ninja", "cmake", "bazel", "buck2", "zig",
    "tsc", "esbuild", "webpack", "rollup", "vite", "turbo", "nx", "next-server", "pod",
    "carthage", "flutter", "dart", "dotnet", "msbuild", "mix", "pip", "uv", "poetry", "go",
    "xcrun", "ibtool", "actool", "codesign", "lipo", "docker-buildx", "pnpm", "yarn", "npm",
    // Usually run by an interpreter; poo finds them in its arguments.
    "gradle", "sbt", "fastlane", "maturin", "meson", "bun-install", "bun-build",
    "gcc", "g++", "ar", "dsymutil", "libtool", "swift-run", "swift-package",
];

/// Windows build tools not claimed by the core stacks. Windows-only so names such as
/// `link` and `lib` keep their Unix meaning.
#[cfg(windows)]
const WINDOWS_BUILD_TOOLS: &[&str] = &["cl", "link", "lib", "clang-cl", "nmake", "vcpkg"];

#[cfg(windows)]
const WINDOWS_WIDE_TOOLS: &[&str] = &["nmake", "vcpkg"];

/// Build tools that run anything (make targets, task graphs, lanes): they keep their whole
/// checkout in use. Code, not rules, so no mod can scope them.
pub const ALWAYS_WIDE: &[&str] = &[
    "make", "gmake", "ninja", "bazel", "buck2", "turbo", "nx", "docker-buildx", "fastlane",
    "maturin", "meson", "ar",
];

pub fn always_wide(tool: &str) -> bool {
    ALWAYS_WIDE.contains(&tool) || {
        #[cfg(windows)]
        {
            WINDOWS_WIDE_TOOLS.contains(&tool)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// Whether a stack may name `tool`: never an interpreter, shell, agent or editor (that would
/// count every node or zsh process as a build), nor a tool that must stay checkout-wide.
pub fn check_stack_tool(tool: &str) -> Result<(), String> {
    let normalized = normalize_exe_name(tool);
    let tool = normalized.as_str();
    if tool.is_empty() || is_interpreter(tool) || is_presence(tool) {
        return Err(format!("`{}` is an interpreter, shell or agent, not a build tool", tool));
    }
    if always_wide(tool) {
        return Err(format!("`{}` runs any task, so it always keeps its whole checkout", tool));
    }
    Ok(())
}

/// Agents, editors, shells and dev servers: a project where one runs is in use (warm), but
/// nothing is being built, so a forced clean only costs a rebuild.
pub const PRESENCE: &[&str] = &[
    "claude", "codex", "agy", "opencode", "cursor-agent", "gemini", "aider", "amp", "goose", "copilot",
    "node", "bun", "deno", "python", "python3", "py", "ruby", "java", "zsh", "bash", "fish", "sh", "nu",
    "pwsh", "powershell", "cmd",
    "nvim", "vim", "emacs", "hx", "tmux", "rust-analyzer", "sourcekit-lsp", "gopls",
];

/// Interpreters and launchers whose arguments say which tool they run.
const INTERPRETERS: &[&str] = &[
    "node", "bun", "deno", "ruby", "java", "php", "perl", "beam.smp", "sh", "bash", "zsh", "dash",
    "py", "pwsh", "powershell", "cmd",
];

fn is_interpreter(name: &str) -> bool {
    let normalized = normalize_exe_name(name);
    let name = normalized.as_str();
    INTERPRETERS.contains(&name) || name.to_ascii_lowercase().starts_with("python")
}

/// Compilers and linkers: they read only what their arguments name and run no scripts, so
/// they never touch a dependency folder they do not name.
const LEAF_TOOLS: &[&str] = &[
    "swift-frontend", "swiftc", "swift-driver", "clang", "clang++", "cc", "c++", "gcc", "g++",
    "ld", "ld64", "lld", "ar", "dsymutil", "libtool", "rustc", "clippy-driver", "ibtool",
    "actool", "codesign", "lipo",
];

pub fn is_leaf(tool: &str) -> bool {
    LEAF_TOOLS.contains(&tool) || {
        #[cfg(windows)]
        {
            matches!(tool, "cl" | "link" | "lib" | "clang-cl")
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

const CARGO_PIN: &[&str] = &["rust.target", "rust.target-custom"];
const DERIVED_DATA_PIN: &[&str] = &["xcode.custom-derived-data", "xcode.derived-data"];
const SWIFTPM_PIN: &[&str] = &["swift.build", "swift.build-output"];

/// Per tool, the flags that say where it writes, and what that covers. `-o` names every
/// output of a compiler but means something else to make or uv; `-derivedDataPath` says
/// where DerivedData goes, not where a project's own SYMROOT points.
const PIN_FLAGS: &[(&[&str], &[&str], Pin)] = &[
    (&["swift-frontend", "swiftc", "swift-driver"], &["-o", "-output-file-map", "-emit-module-path"], Pin::All),
    (&["clang", "clang++", "cc", "c++", "gcc", "g++", "ld", "ld64", "lld", "dsymutil", "libtool"], &["-o"], Pin::All),
    (&["rustc", "clippy-driver"], &["--out-dir", "-o"], Pin::All),
    (&["xcodebuild"], &["-derivedDataPath"], Pin::Rules(DERIVED_DATA_PIN)),
    (&["cargo", "cargo-nextest"], &["--target-dir"], Pin::Rules(CARGO_PIN)),
    (&["swift-build", "swift-test", "swift-run", "swift-package"], &["--scratch-path", "--build-path"], Pin::Rules(SWIFTPM_PIN)),
];

/// Per tool, flags whose value is a folder it works on (`Dir`) or a file in one (`Parent`).
#[derive(Clone, Copy, PartialEq)]
enum DirKind {
    Dir,
    Parent,
}
const DIR_FLAGS: &[(&[&str], &str, DirKind)] = &[
    (&["make", "gmake", "ninja", "cargo", "meson", "go", "pnpm"], "-C", DirKind::Dir),
    (&["make", "gmake"], "--directory", DirKind::Dir),
    (&["cargo", "cargo-nextest"], "--manifest-path", DirKind::Parent),
    (&["swift-build", "swift-test", "swift-run", "swift-package"], "--package-path", DirKind::Dir),
    (&["xcodebuild"], "-project", DirKind::Parent),
    (&["xcodebuild"], "-workspace", DirKind::Parent),
    (&["gradle", "gradlew"], "-p", DirKind::Dir),
    (&["gradle", "gradlew"], "--project-dir", DirKind::Dir),
    (&["mvn"], "-f", DirKind::Parent),
    (&["mvn"], "--file", DirKind::Parent),
    (&["npm"], "--prefix", DirKind::Dir),
    (&["pnpm"], "--dir", DirKind::Dir),
    (&["yarn", "bun-install", "bun-build"], "--cwd", DirKind::Dir),
    (&["tsc"], "-p", DirKind::Parent),
    (&["tsc"], "--project", DirKind::Parent),
    (&["bazel"], "--workspace_directory", DirKind::Dir),
];

/// Flags whose value is a path even without a slash in it (`-derivedDataPath .dd`).
const PATH_FLAGS: &[&str] = &[
    "-o", "-output-file-map", "-emit-module-path", "-derivedDataPath", "--target-dir",
    "--scratch-path", "--build-path", "--out-dir", "--outDir", "--outdir", "-module-cache-path",
    "-I", "-F", "-L", "-archivePath", "-exportPath", "-resultBundlePath",
];

/// Script names too generic to name a tool: use the package they live in instead.
const GENERIC_SCRIPTS: &[&str] = &["cli", "index", "main", "bin", "run", "start", "entry", "bootstrap", "launcher"];

/// Cross and versioned compilers are the compiler: `arm-none-eabi-gcc` is gcc, `clang-18`
/// clang.
fn native_tool(name: &str) -> String {
    let base = match name.rsplit_once('-') {
        Some((h, v)) if !h.is_empty() && !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.') => h,
        _ => name,
    };
    for t in ["gcc", "g++", "clang", "clang++", "cc", "c++", "ld", "ar"] {
        if base.len() > t.len() && base.ends_with(t) && base[..base.len() - t.len()].ends_with('-') {
            return t.to_string();
        }
    }
    base.to_string()
}

/// The tool a process runs: an interpreter's script or main class from its arguments, or
/// for other processes their own (normalized) name.
pub fn resolve_tool(name: &str, args: &[String]) -> String {
    let normalized = normalize_exe_name(name);
    let name = normalized.as_str();
    if !is_interpreter(name) {
        return native_tool(name);
    }
    let rest: &[String] = if args.is_empty() { args } else { &args[1..] };
    let lower = name.to_ascii_lowercase();
    let found = match lower.as_str() {
        "java" => java_tool(rest),
        "beam.smp" => rest.iter().skip_while(|a| *a != "-extra").nth(1).map(|s| script_tool(s)),
        n if n.starts_with("python") || n == "py" => python_tool(rest),
        "bun" => bun_tool(rest),
        "cmd" if rest.first().map_or(false, |a| a.eq_ignore_ascii_case("/c") || a.eq_ignore_ascii_case("/k")) => None,
        "powershell" | "pwsh"
            if rest.iter().any(|a| {
                matches!(a.to_ascii_lowercase().as_str(), "-command" | "-c" | "-encodedcommand" | "-ec")
            }) =>
        {
            None
        }
        _ => {
            // node, deno, ruby, php, perl, shells: the first argument that is not a flag.
            // `sh -c "..."` runs a command line whose tools show up as their own processes.
            if rest.first().map_or(false, |a| a == "-c") {
                None
            } else {
                let skip_value = |a: &str| matches!(a, "-r" | "--require" | "--import" | "--loader" | "-e" | "--eval");
                let mut it = rest.iter();
                let mut script = None;
                let mut prev_flag = false;
                while let Some(a) = it.next() {
                    if skip_value(a) {
                        it.next();
                        prev_flag = false;
                    } else if a.starts_with('-') {
                        prev_flag = !a.contains('=');
                    } else if prev_flag && flag_value(a) {
                        // `--conditions development`, `--inspect-port 9229`
                        prev_flag = false;
                    } else {
                        if lower == "deno" && matches!(a.as_str(), "run" | "task") {
                            continue;
                        }
                        script = Some(a);
                        break;
                    }
                }
                script.map(|s| script_tool(s))
            }
        }
    };
    found.filter(|t| !t.is_empty()).unwrap_or_else(|| name.to_string())
}

/// `.../node_modules/vite/bin/vite.js` is vite, `.../npm/bin/npm-cli.js` npm,
/// `.yarn/releases/yarn-4.1.0.cjs` yarn, `.../@rspack/cli/bin/cli.js` rspack, `./gradlew` gradlew.
fn script_tool(script: &str) -> String {
    let p = Path::new(script);
    let mut stem = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    for ext in [".js", ".cjs", ".mjs", ".ts", ".rb", ".py", ".php", ".pl", ".sh", ".ps1", ".cmd", ".bat", ".snapshot"] {
        if let Some(s) = stem.strip_suffix(ext) {
            stem = s.to_string();
        }
    }
    // flutter_tools.snapshot is the flutter tool.
    if stem == "flutter_tools" {
        return "flutter".into();
    }
    // yarn-4.1.0, pip3.12
    if let Some(i) = stem.find(|c: char| c.is_ascii_digit()) {
        let head = stem[..i].trim_end_matches(['-', '.', '_']);
        if !head.is_empty() && stem[i..].chars().all(|c| c.is_ascii_digit() || c == '.') {
            stem = head.to_string();
        }
    }
    if GENERIC_SCRIPTS.contains(&stem.as_str()) || stem.is_empty() {
        let comps: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
        if let Some(i) = comps.iter().rposition(|c| c == "node_modules") {
            let pkg = comps.get(i + 1).cloned().unwrap_or_default();
            stem = match pkg.strip_prefix('@') {
                Some(scope) => {
                    let name = comps.get(i + 2).cloned().unwrap_or_default();
                    if GENERIC_SCRIPTS.contains(&name.as_str()) { scope.to_string() } else { name }
                }
                None => pkg,
            };
        }
    }
    let stem = stem.strip_suffix("-cli").map(str::to_string).unwrap_or(stem);
    match stem.as_str() {
        "pip3" => "pip".into(),
        "mvnw" => "mvn".into(),
        "bundler" => "bundle".into(),
        _ => stem,
    }
}

/// A word after a flag that names no file (no `/`, no `.`) is that flag's value.
fn flag_value(a: &str) -> bool {
    !has_sep(a) && !a.contains('.')
}

fn python_tool(rest: &[String]) -> Option<String> {
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "-m" {
            return it.next().map(|m| script_tool(m.split('.').next().unwrap_or(m)));
        }
        if a == "-c" {
            return None;
        }
        if matches!(a.as_str(), "-X" | "-W" | "-Q") {
            it.next();
            continue;
        }
        if !a.starts_with('-') {
            return Some(script_tool(a));
        }
    }
    None
}

fn bun_tool(rest: &[String]) -> Option<String> {
    let first = rest.iter().find(|a| !a.starts_with('-'))?;
    Some(match first.as_str() {
        "install" | "i" | "add" | "a" | "remove" | "rm" | "update" | "upgrade" | "link" | "pm" => "bun-install".into(),
        "build" => "bun-build".into(),
        "run" | "x" | "exec" => rest.iter().filter(|a| !a.starts_with('-')).nth(1).map(|s| script_tool(s))?,
        s => script_tool(s),
    })
}

fn java_tool(rest: &[String]) -> Option<String> {
    let has = |needle: &str| rest.iter().any(|a| a.contains(needle));
    if has("org.gradle.") || has("gradle-wrapper.jar") || has("gradle-launcher") {
        Some("gradle".into())
    } else if has("org.codehaus.plexus.classworlds") || has("org.apache.maven.") {
        Some("mvn".into())
    } else if has("xsbt.boot.Boot") || has("sbt-launch") {
        Some("sbt".into())
    } else if has("com.google.devtools.build.lib.bazel") {
        Some("bazel".into())
    } else {
        None
    }
}

/// What a tool's arguments say.
#[derive(Default)]
pub struct Args {
    pub paths: BTreeSet<PathBuf>,
    pub dirs: Vec<PathBuf>,
    pub pin: Pin,
    /// Every response file could be read.
    pub complete: bool,
}

/// `a/../b` and `./` removed without touching the disk.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

fn normalize_exe_name(name: &str) -> String {
    if name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".exe") {
        name[..name.len() - 4].to_ascii_lowercase()
    } else {
        name.to_string()
    }
}

#[cfg(windows)]
fn windows_tool_name(name: &str) -> String {
    let trimmed = name.trim().trim_matches('"');
    let base = Path::new(trimmed).file_name().and_then(|s| s.to_str()).unwrap_or(trimmed);
    let lower = base.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn has_sep(v: &str) -> bool {
    v.contains('/') || (cfg!(windows) && v.contains('\\'))
}

fn ends_sep(v: &str) -> bool {
    v.ends_with('/') || (cfg!(windows) && v.ends_with('\\'))
}

fn path_starts_with(child: &Path, parent: &Path) -> bool {
    #[cfg(windows)]
    {
        fn normalized(path: &Path) -> String {
            let native = crate::util::display_path(path).replace('/', "\\");
            native.trim_end_matches('\\').to_ascii_lowercase()
        }
        let child = normalized(child);
        let parent = normalized(parent);
        if parent.is_empty() {
            return child.is_empty();
        }
        child == parent
            || (child.starts_with(&parent) && child.as_bytes().get(parent.len()) == Some(&b'\\'))
    }
    #[cfg(not(windows))]
    {
        child.starts_with(parent)
    }
}

fn resolve(v: &str, cwd: &Path) -> PathBuf {
    let p = Path::new(v);
    normalize(&if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) })
}

/// Split a response file the way a shell would: whitespace separates, quotes group,
/// backslash escapes (`"/r/My App/Pods"` is one path).
fn split_response(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') if !cfg!(windows) || matches!(chars.peek(), Some(&'"')) => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                started = true;
            }
            (Some('"'), '\\') | (None, '\\') => {
                cur.push('\\');
                started = true;
            }
            (Some(_), c) => cur.push(c),
            (None, '"') | (None, '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (None, c) => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

#[cfg(windows)]
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len()).filter(|p| p.eq_ignore_ascii_case(prefix)).map(|_| &s[prefix.len()..])
}

#[cfg(windows)]
fn msbuild_property_value(t: &str) -> Option<&str> {
    let rest = ["/p:", "/property:", "-p:", "--property:"].iter().find_map(|p| strip_prefix_ci(t, p))?;
    let (name, value) = rest.split_once('=')?;
    let lower = name.to_ascii_lowercase();
    (lower == "outdir" || lower.ends_with("path") || lower.ends_with("dir") || lower.ends_with("directory")).then_some(value)
}

/// Paths, folders and pinning from `tool`'s arguments (argv[0] first). Compilers' `@file`
/// response files are read too; every other argument of a compiler counts as a path, since
/// it reads only what it is given (`-isystem vendor`, `main.c`).
pub fn parse_args(tool: &str, args: &[String], cwd: &Path) -> Args {
    let leaf = is_leaf(tool);
    let mut out = Args { complete: true, ..Default::default() };
    let mut tokens: Vec<String> = vec![];
    for a in args.iter().skip(1) {
        // `@executable_path/..` in a linker's -rpath is a path, not a response file.
        let dyld = ["@executable_path", "@loader_path", "@rpath"].iter().any(|p| a.starts_with(p));
        if let Some(f) = a.strip_prefix('@').filter(|_| leaf && !dyld) {
            let f = cwd.join(f);
            match std::fs::metadata(&f).ok().filter(|m| m.is_file() && m.len() < 8 << 20).and_then(|_| std::fs::read_to_string(&f).ok()) {
                Some(s) => {
                    let inner = split_response(&s);
                    // Nested response files are not followed: what they name stays unknown.
                    if inner.iter().any(|t| t.starts_with('@') && !["@executable_path", "@loader_path", "@rpath"].iter().any(|p| t.starts_with(p))) {
                        out.complete = false;
                    }
                    tokens.extend(inner);
                }
                None => out.complete = false,
            }
            continue;
        }
        tokens.push(a.clone());
    }
    let pin = PIN_FLAGS.iter().find(|(t, _, _)| t.contains(&tool));
    let pins = |f: &str| pin.map_or(false, |(_, flags, _)| flags.contains(&f));
    let dir_flag = |f: &str| {
        if let Some(kind) = DIR_FLAGS.iter().find(|(t, fl, _)| *fl == f && t.contains(&tool)).map(|x| x.2) {
            return Some(kind);
        }
        #[cfg(windows)]
        if f.starts_with('/') {
            let alt = format!("-{}", &f[1..]);
            return DIR_FLAGS.iter().find(|(t, fl, _)| *fl == alt && t.contains(&tool)).map(|x| x.2);
        }
        None
    };
    let add_dir = |out: &mut Args, v: &str, kind: DirKind| {
        let p = resolve(v, cwd);
        let looks_file = p.extension().is_some() && !ends_sep(v);
        let d = if kind == DirKind::Parent && looks_file { p.parent().map(Path::to_path_buf).unwrap_or(p.clone()) } else { p.clone() };
        add_path(&mut out.paths, v, cwd, true);
        if !out.dirs.contains(&d) {
            out.dirs.push(d);
        }
    };
    let mut pinned = false;
    let mut pending: Option<String> = None;
    let mut pending_output = false;
    for t in &tokens {
        if let Some(f) = pending.take() {
            pinned |= pins(&f);
            if pending_output {
                pending_output = false;
                if !t.is_empty() {
                    add_dir(&mut out, t, DirKind::Parent);
                }
            } else {
                match dir_flag(&f) {
                    Some(kind) => add_dir(&mut out, t, kind),
                    None => add_path(&mut out.paths, t, cwd, true),
                }
            }
            continue;
        }
        #[cfg(windows)]
        if t.starts_with('/') {
            if matches!(tool, "msbuild" | "dotnet") {
                if let Some(v) = msbuild_property_value(t) {
                    if !v.is_empty() {
                        add_dir(&mut out, v, DirKind::Parent);
                    }
                    continue;
                }
            }
            if let Some(v) = strip_prefix_ci(t, "/out:") {
                if !v.is_empty() {
                    add_dir(&mut out, v, DirKind::Parent);
                }
                continue;
            }
            if matches!(tool, "cl" | "clang-cl" | "link" | "lib") {
                if let Some(v) = strip_prefix_ci(t, "/libpath:") {
                    add_path(&mut out.paths, v, cwd, true);
                    continue;
                }
                if let Some(rest) = ["/fe", "/fo", "/fd", "/fp"].iter().find_map(|p| strip_prefix_ci(t, p)) {
                    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')).unwrap_or(rest);
                    if rest.is_empty() {
                        pending = Some(t.clone());
                        pending_output = true;
                    } else {
                        add_dir(&mut out, rest, DirKind::Parent);
                    }
                    continue;
                }
            }
            if dir_flag(t).is_some() {
                pending = Some(t.clone());
                pending_output = false;
            }
            continue;
        }
        if t.starts_with('-') {
            #[cfg(windows)]
            if matches!(tool, "msbuild" | "dotnet") {
                if let Some(v) = msbuild_property_value(t) {
                    if !v.is_empty() {
                        add_dir(&mut out, v, DirKind::Parent);
                    }
                    continue;
                }
            }
            if let Some((k, v)) = t.split_once('=') {
                pinned |= pins(k);
                match dir_flag(k) {
                    Some(kind) => add_dir(&mut out, v, kind),
                    None => add_path(&mut out.paths, v, cwd, leaf || PATH_FLAGS.contains(&k)),
                }
            } else if PATH_FLAGS.contains(&t.as_str()) || pins(t) || dir_flag(t).is_some() {
                pending = Some(t.clone());
            } else if let Some(v) = ["-I", "-F", "-L"].iter().find_map(|f| t.strip_prefix(f)).filter(|v| !v.is_empty()) {
                add_path(&mut out.paths, v, cwd, true);
            }
            continue;
        }
        // Build settings: `SYMROOT=build`, `CONFIGURATION_BUILD_DIR=out`.
        if let Some((k, v)) = t.split_once('=') {
            let setting = !k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if setting && ["ROOT", "DIR", "PATH", "LOCATION"].iter().any(|e| k.ends_with(e)) {
                add_path(&mut out.paths, v, cwd, true);
                continue;
            }
        }
        add_path(&mut out.paths, t, cwd, leaf);
    }
    if pinned {
        out.pin = pin.map_or(Pin::None, |p| p.2);
    }
    out
}

fn add_path(paths: &mut BTreeSet<PathBuf>, v: &str, cwd: &Path, is_path: bool) {
    if v.is_empty() || !(is_path || has_sep(v)) || v.contains("://") {
        return;
    }
    // rustc's `-L dependency=/abs/path`, xcodebuild's `SYMROOT=build`.
    if let Some((k, rest)) = v.split_once('=') {
        if !k.is_empty() && !k.contains('/') && !rest.is_empty() {
            paths.insert(resolve(rest, cwd));
            return;
        }
    }
    paths.insert(resolve(v, cwd));
}

/// What the built-in rules say about an item's rule, for scoping builds near it. Only rules
/// and stacks from the core mod count; a mod or config can never narrow it.
pub struct Scope<'a> {
    pub rule: &'a str,
    /// Tools of the rule's stacks: the toolchain that writes this output.
    pub tools: Vec<&'a str>,
    /// Packages of these stacks never read each other's output (SwiftPM).
    pub isolated: bool,
    /// The item sits inside another build folder of the same tool (a rule's
    /// `params.parent_name`, SwiftPM's `.build/out`): a build writing to that folder writes
    /// here too, and its package is one level further up.
    pub nested: bool,
}

/// Whether build process `p` may be writing or reading `item`. When unsure, it is.
///
/// 1. It works inside the item, or names a path inside it: yes.
/// 2. The item is not in a checkout `p` works in (`checkout` None): no.
/// 3. Everything else in that checkout stays in use unless poo knows better. It knows better
///    only for build output (`scope` is Some) of the tool's own toolchain, when it read the
///    tool's arguments, and the tool is not one that runs anything (make, turbo):
///    - a tool that said where it writes this kind of output (`-derivedDataPath`,
///      `--target-dir`, a compiler's `-o`) does not use another copy of it;
///    - in stacks whose packages stay apart (SwiftPM), a build uses only items at or
///      above its parent folder: `swift build` in one package leaves its sibling's `.build`.
///
/// Another toolchain's output stays in use (Xcode links a Rust staticlib from target/,
/// `go:embed` reads web/dist), and so do dependencies and caches (Xcode run-script phases
/// and Gradle read node_modules in React Native apps).
pub fn build_touches(p: &Proc, item: &Path, checkout: Option<&Path>, scope: Option<&Scope>) -> bool {
    if p.works_in(item) || p.names(item) {
        return true;
    }
    let Some(k) = checkout else { return false };
    let Some(s) = scope else { return true };
    if !p.args_known || always_wide(&p.tool) || !s.tools.contains(&p.tool.as_str()) {
        return true;
    }
    if p.pins(s.rule) {
        return s.nested && item.parent().is_some_and(|parent| p.names(parent));
    }
    if s.isolated {
        return near(p, item, k, s.nested);
    }
    true
}

fn near(p: &Proc, item: &Path, checkout: &Path, nested: bool) -> bool {
    if !path_starts_with(item, checkout) {
        // Outside the checkout but attributed to it: no folders to compare.
        return true;
    }
    let parent = item.ancestors().nth(if nested { 2 } else { 1 }).unwrap_or(item);
    p.dirs
        .iter()
        .filter(|d| path_starts_with(d, checkout))
        .any(|d| path_starts_with(d, parent) || path_starts_with(item, d))
}

/// Running processes, or nothing when they cannot be listed. Cleaning uses `try_list`.
pub fn list() -> Vec<Proc> {
    try_list().unwrap_or_default()
}

/// Whether to read a process's arguments: build tools and interpreters that may run one.
#[cfg(unix)]
fn wants_args(name: &str) -> bool {
    is_build_tool(&native_tool(name), &[]) || is_interpreter(name)
}

#[cfg(windows)]
fn wants_args(name: &str) -> bool {
    let name = windows_tool_name(name);
    is_build_tool(&native_tool(&name), &[]) || is_interpreter(&name)
}

#[cfg(not(any(unix, windows)))]
fn wants_args(name: &str) -> bool {
    is_build_tool(&native_tool(name), &[]) || is_interpreter(name)
}

/// Running processes, or None when the list could not be read (then poo cannot tell
/// whether a build is running, and skips).
#[cfg(target_os = "macos")]
pub fn try_list() -> Option<Vec<Proc>> {
    use std::ffi::CStr;
    const PROC_PIDVNODEPATHINFO: i32 = 9;
    const VNODE_INFO_SIZE: usize = 152;
    const PATH_MAX: usize = 1024;
    let mut pids = vec![0i32; 8192];
    let n = unsafe {
        libc::proc_listallpids(pids.as_mut_ptr() as *mut libc::c_void, (pids.len() * 4) as i32)
    };
    if n <= 0 {
        return None;
    }
    pids.truncate(n as usize);
    let mut out = vec![];
    let mut buf = vec![0u8; (VNODE_INFO_SIZE + PATH_MAX) * 2];
    for pid in pids {
        if pid <= 0 {
            continue;
        }
        let r = unsafe {
            libc::proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as i32)
        };
        if r <= 0 {
            continue;
        }
        let path_bytes = &buf[VNODE_INFO_SIZE..VNODE_INFO_SIZE + PATH_MAX];
        let Ok(cwd) = CStr::from_bytes_until_nul(path_bytes) else { continue };
        // GUI apps run with cwd "/": keep them, running_apps checks need their names.
        let cwd = cwd.to_string_lossy().to_string();
        if cwd.is_empty() {
            continue;
        }
        let mut name_buf = [0u8; 256];
        let len = unsafe { libc::proc_name(pid, name_buf.as_mut_ptr() as *mut libc::c_void, 256) };
        let name = if len > 0 {
            String::from_utf8_lossy(&name_buf[..len as usize]).to_string()
        } else {
            String::new()
        };
        let cwd = PathBuf::from(cwd);
        let mut p = match wants_args(&name).then(|| args_of(pid)).flatten() {
            Some((args, env)) => Proc::with_args(pid, &name, &cwd, &args, &env),
            None => Proc::bare(pid, &name, &cwd),
        };
        let mut exe_buf = [0u8; 4096];
        let len = unsafe { libc::proc_pidpath(pid, exe_buf.as_mut_ptr() as *mut libc::c_void, exe_buf.len() as u32) };
        if len > 0 {
            use std::os::unix::ffi::OsStrExt;
            p.exe = Some(PathBuf::from(std::ffi::OsStr::from_bytes(&exe_buf[..len as usize])));
        }
        out.push(p);
    }
    Some(out)
}

/// Env vars worth reading from a build process.
const ENV_KEYS: &[&str] = &["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"];

/// A process's arguments (argv[0] first) and the env vars in ENV_KEYS, or None when they
/// cannot be read.
#[cfg(target_os = "macos")]
fn args_of(pid: i32) -> Option<(Vec<String>, Vec<(String, String)>)> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) };
    if ok != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr() as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) };
    if ok != 0 || size < 4 {
        return None;
    }
    buf.truncate(size);
    // Layout: argc, the exec path, NUL padding, argc NUL-terminated arguments, then env.
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let rest = &buf[4..];
    let end = rest.iter().position(|b| *b == 0)?;
    let rest = &rest[end..];
    let start = rest.iter().position(|b| *b != 0)?;
    let mut parts = rest[start..].split(|b| *b == 0);
    let args: Vec<String> = parts.by_ref().take(argc).map(|s| String::from_utf8_lossy(s).to_string()).collect();
    // A short list (truncated buffer, an empty argv[0]) is not the real one.
    if args.len() < argc {
        return None;
    }
    let env = parts.take_while(|s| !s.is_empty()).filter_map(|s| env_pair(&String::from_utf8_lossy(s))).collect();
    Some((args, env))
}

#[cfg(unix)]
fn env_pair(kv: &str) -> Option<(String, String)> {
    let (k, v) = kv.split_once('=')?;
    ENV_KEYS.contains(&k).then(|| (k.to_string(), v.to_string()))
}

/// Linux and other Unix systems: the process list from /proc.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn try_list() -> Option<Vec<Proc>> {
    let mut out = vec![];
    let rd = std::fs::read_dir("/proc").ok()?;
    for e in rd.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
        let Ok(cwd) = std::fs::read_link(e.path().join("cwd")) else { continue };
        let name = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
        let split = |raw: Vec<u8>| -> Vec<String> {
            raw.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).to_string()).collect()
        };
        let p = match std::fs::read(e.path().join("cmdline")).ok().filter(|_| wants_args(&name)) {
            Some(raw) => {
                let args = split(raw);
                let env: Vec<(String, String)> = std::fs::read(e.path().join("environ"))
                    .map(|raw| split(raw).iter().filter_map(|kv| env_pair(kv)).collect())
                    .unwrap_or_default();
                Proc::with_args(pid, &name, &cwd, &args, &env)
            }
            None => Proc::bare(pid, &name, &cwd),
        };
        let mut p = p;
        p.exe = std::fs::read_link(e.path().join("exe")).ok();
        out.push(p);
    }
    Some(out)
}

/// Whether a process whose name is a build tool or interpreter makes the whole Windows
/// process list unknown when its cwd or arguments were not read. Ordinary apps may be
/// returned with an empty cwd: their name is all `running_apps` checks need.
pub fn unreadable_known_build_tool_is_unknown(name: &str, cwd_read: bool, args_read: bool) -> bool {
    wants_args(name) && (!cwd_read || !args_read)
}

/// Windows processes from a Toolhelp snapshot. Known build tools and interpreters must have
/// both cwd and command line readable from their PEB and limited-information command line;
/// if one is inaccessible or malformed the whole list is `None` so cleaning fails closed.
/// Other processes keep their name even when their cwd cannot be read. PID reuse is not
/// detected because no process handle is held between calls.
#[cfg(windows)]
pub fn try_list() -> Option<Vec<Proc>> {
    windows_impl::try_list()
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        IsWow64Process, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    const PROCESS_BASIC_INFORMATION_CLASS: u32 = 0;
    const PROCESS_COMMAND_LINE_INFORMATION_CLASS: u32 = 60;
    const PROCESS_WOW64_INFORMATION_CLASS: u32 = 26;
    const MAX_COMMAND_LINE_BYTES: usize = 256 * 1024;
    const MAX_CWD_BYTES: usize = 64 * 1024;
    const MAX_ENV_BYTES: usize = 1024 * 1024;
    const PAGE_SIZE: usize = 4096;

    const PEB64_PROCESS_PARAMETERS_OFFSET: usize = 0x20;
    const PARAMS64_CURRENT_DIRECTORY_OFFSET: usize = 0x38;
    const PARAMS64_ENVIRONMENT_OFFSET: usize = 0x80;
    const PEB32_PROCESS_PARAMETERS_OFFSET: usize = 0x10;
    const PARAMS32_CURRENT_DIRECTORY_OFFSET: usize = 0x24;
    const PARAMS32_ENVIRONMENT_OFFSET: usize = 0x48;

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            process_handle: HANDLE,
            process_information_class: u32,
            process_information: *mut c_void,
            process_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn ReadProcessMemory(
            process: HANDLE,
            base_address: *const c_void,
            buffer: *mut c_void,
            size: usize,
            bytes_read: *mut usize,
        ) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcessBasicInformation {
        exit_status: i32,
        peb_base_address: usize,
        affinity_mask: usize,
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
    }

    impl Default for ProcessBasicInformation {
        fn default() -> Self {
            Self {
                exit_status: 0,
                peb_base_address: 0,
                affinity_mask: 0,
                base_priority: 0,
                unique_process_id: 0,
                inherited_from_unique_process_id: 0,
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RemoteUnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    struct OwnedHandle(HANDLE);

    impl OwnedHandle {
        fn new(handle: HANDLE) -> Option<Self> {
            (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    struct Entry {
        pid: u32,
        name: String,
    }

    #[derive(Default)]
    struct Inspection {
        exe: Option<PathBuf>,
        cwd: Option<PathBuf>,
        args: Option<Vec<String>>,
        env: Option<Vec<(String, String)>>,
    }

    fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
        OwnedHandle::new(unsafe { OpenProcess(access, 0, pid) })
    }

    pub(super) fn process_alive(pid: u32) -> bool {
        let Some(h) = open_process(pid, SYNCHRONIZE) else {
            return (unsafe { GetLastError() }) != ERROR_INVALID_PARAMETER;
        };
        match unsafe { WaitForSingleObject(h.0, 0) } {
            WAIT_OBJECT_0 => false,
            WAIT_TIMEOUT => true,
            _ => (unsafe { GetLastError() }) != ERROR_INVALID_PARAMETER,
        }
    }

    fn wide_to_string(wide: &[u16]) -> String {
        let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end])
    }

    fn snapshot_entries() -> Option<Vec<Entry>> {
        let snapshot = OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })?;
        let mut raw = PROCESSENTRY32W::default();
        raw.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snapshot.0, &mut raw) } == 0 {
            return None;
        }
        let mut entries = Vec::new();
        loop {
            let name = windows_tool_name(&wide_to_string(&raw.szExeFile));
            entries.push(Entry { pid: raw.th32ProcessID, name });
            if unsafe { Process32NextW(snapshot.0, &mut raw) } == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_NO_MORE_FILES {
                    return None;
                }
                break;
            }
        }
        Some(entries)
    }

    fn process_image_path(handle: HANDLE) -> Option<String> {
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
        (ok != 0 && len > 0 && len as usize <= buf.len()).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }

    fn image_name(pid: u32) -> Option<String> {
        let handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        process_image_path(handle.0).map(|p| windows_tool_name(&p))
    }

    fn read_remote(handle: HANDLE, address: usize, buf: &mut [u8]) -> bool {
        if address == 0 || buf.is_empty() {
            return false;
        }
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                handle,
                address as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut read,
            )
        };
        ok != 0 && read == buf.len()
    }

    fn read_usize(handle: HANDLE, address: usize) -> Option<usize> {
        let mut value = 0usize;
        let buf = unsafe { std::slice::from_raw_parts_mut(&mut value as *mut usize as *mut u8, size_of::<usize>()) };
        read_remote(handle, address, buf).then_some(value)
    }

    fn read_remote_struct<T: Copy>(handle: HANDLE, address: usize) -> Option<T> {
        let mut raw = vec![0u8; size_of::<T>()];
        if !read_remote(handle, address, &mut raw) {
            return None;
        }
        Some(unsafe { std::ptr::read_unaligned(raw.as_ptr() as *const T) })
    }

    fn read_usize32(handle: HANDLE, address: usize) -> Option<usize> {
        let mut raw = [0u8; 4];
        read_remote(handle, address, &mut raw).then(|| u32::from_le_bytes(raw) as usize)
    }

    fn read_unicode_string32(handle: HANDLE, address: usize, max_bytes: usize) -> Option<String> {
        let mut raw = [0u8; 8];
        if !read_remote(handle, address, &mut raw) {
            return None;
        }
        let len = u16::from_le_bytes([raw[0], raw[1]]) as usize;
        let max = u16::from_le_bytes([raw[2], raw[3]]) as usize;
        let ptr = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
        if len == 0 || len % 2 != 0 || len > max || len > max_bytes || ptr == 0 || ptr % 2 != 0 {
            return None;
        }
        let mut wide = vec![0u16; len / 2];
        let buf = unsafe { std::slice::from_raw_parts_mut(wide.as_mut_ptr() as *mut u8, len) };
        if !read_remote(handle, ptr, buf) {
            return None;
        }
        while wide.last() == Some(&0) {
            wide.pop();
        }
        (!wide.is_empty()).then(|| String::from_utf16_lossy(&wide))
    }

    fn is_wow64(handle: HANDLE) -> bool {
        let mut wow = 0i32;
        unsafe { IsWow64Process(handle, &mut wow) != 0 && wow != 0 }
    }

    fn wow64_peb(handle: HANDLE) -> Option<usize> {
        let mut peb = 0usize;
        let mut returned = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                PROCESS_WOW64_INFORMATION_CLASS,
                &mut peb as *mut usize as *mut c_void,
                size_of::<usize>() as u32,
                &mut returned,
            )
        };
        (status >= 0 && peb != 0).then_some(peb)
    }

    fn read_unicode_string(handle: HANDLE, address: usize, max_bytes: usize) -> Option<String> {
        let us: RemoteUnicodeString = read_remote_struct(handle, address)?;
        let len = us.length as usize;
        if len == 0 || len % 2 != 0 || len > us.maximum_length as usize || len > max_bytes {
            return None;
        }
        let ptr = us.buffer as usize;
        if ptr == 0 || ptr % 2 != 0 {
            return None;
        }
        let mut wide = vec![0u16; len / 2];
        let buf = unsafe { std::slice::from_raw_parts_mut(wide.as_mut_ptr() as *mut u8, len) };
        if !read_remote(handle, ptr, buf) {
            return None;
        }
        while wide.last() == Some(&0) {
            wide.pop();
        }
        (!wide.is_empty()).then(|| String::from_utf16_lossy(&wide))
    }

    fn env_end(bytes: &[u8]) -> bool {
        let mut i = 0;
        while i + 4 <= bytes.len() {
            if bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 0 && bytes[i + 3] == 0 {
                return true;
            }
            i += 2;
        }
        false
    }

    fn parse_environment(bytes: &[u8]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i + 1 < bytes.len() {
            let unit = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
            if unit == 0 {
                if i == start {
                    break;
                }
                let wide: Vec<u16> = bytes[start..i]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let entry = String::from_utf16_lossy(&wide);
                if let Some((key, value)) = entry.split_once('=') {
                    if let Some(want) = ENV_KEYS.iter().find(|w| key.eq_ignore_ascii_case(w)) {
                        if !value.is_empty() {
                            out.push((want.to_string(), value.to_string()));
                        }
                    }
                }
                start = i + 2;
            }
            i += 2;
        }
        out
    }

    fn read_environment(handle: HANDLE, address: usize) -> Option<Vec<(String, String)>> {
        if address == 0 || address % 2 != 0 {
            return None;
        }
        let mut bytes = Vec::new();
        let mut addr = address;
        while bytes.len() < MAX_ENV_BYTES {
            let page_remaining = PAGE_SIZE - (addr % PAGE_SIZE);
            let remaining = (MAX_ENV_BYTES - bytes.len()) & !1;
            let size = page_remaining.min(remaining) & !1;
            if size == 0 {
                return None;
            }
            let mut chunk = vec![0u8; size];
            let mut read = 0usize;
            let ok = unsafe {
                ReadProcessMemory(
                    handle,
                    addr as *const c_void,
                    chunk.as_mut_ptr() as *mut c_void,
                    size,
                    &mut read,
                )
            };
            if read == 0 || read > size || read % 2 != 0 {
                return None;
            }
            bytes.extend_from_slice(&chunk[..read]);
            if env_end(&bytes) {
                return Some(parse_environment(&bytes));
            }
            if ok == 0 || read < size {
                return None;
            }
            addr = addr.checked_add(read)?;
        }
        None
    }

    fn read_process_parameters(handle: HANDLE, is32: bool) -> (Option<PathBuf>, Option<Vec<(String, String)>>) {
        let peb_base = if is32 {
            let Some(peb) = wow64_peb(handle) else {
                return (None, None);
            };
            peb
        } else {
            let mut pbi = ProcessBasicInformation::default();
            let mut returned = 0u32;
            let status = unsafe {
                NtQueryInformationProcess(
                    handle,
                    PROCESS_BASIC_INFORMATION_CLASS,
                    &mut pbi as *mut _ as *mut c_void,
                    size_of::<ProcessBasicInformation>() as u32,
                    &mut returned,
                )
            };
            if status < 0 || pbi.peb_base_address == 0 {
                return (None, None);
            }
            pbi.peb_base_address
        };
        let (params_off, cwd_off, env_off) = if is32 {
            (PEB32_PROCESS_PARAMETERS_OFFSET, PARAMS32_CURRENT_DIRECTORY_OFFSET, PARAMS32_ENVIRONMENT_OFFSET)
        } else {
            (
                PEB64_PROCESS_PARAMETERS_OFFSET,
                PARAMS64_CURRENT_DIRECTORY_OFFSET,
                PARAMS64_ENVIRONMENT_OFFSET,
            )
        };
        let Some(params_addr) = peb_base.checked_add(params_off) else {
            return (None, None);
        };
        let params_ptr = if is32 { read_usize32(handle, params_addr) } else { read_usize(handle, params_addr) };
        let Some(params) = params_ptr else {
            return (None, None);
        };
        if params == 0 {
            return (None, None);
        }
        let cwd = params
            .checked_add(cwd_off)
            .and_then(|addr| {
                if is32 {
                    read_unicode_string32(handle, addr, MAX_CWD_BYTES)
                } else {
                    read_unicode_string(handle, addr, MAX_CWD_BYTES)
                }
            })
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let env = params
            .checked_add(env_off)
            .and_then(|addr| if is32 { read_usize32(handle, addr) } else { read_usize(handle, addr) })
            .and_then(|ptr| read_environment(handle, ptr));
        (cwd, env)
    }

    fn command_line(handle: HANDLE) -> Option<String> {
        let mut needed = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION_CLASS,
                std::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        let needed_usize = needed as usize;
        if needed_usize == 0 && status < 0 {
            return None;
        }
        if needed_usize == 0 {
            return None;
        }
        if needed_usize < size_of::<RemoteUnicodeString>() || needed_usize > MAX_COMMAND_LINE_BYTES {
            return None;
        }
        let mut buf = vec![0u8; needed_usize];
        let mut returned = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION_CLASS,
                buf.as_mut_ptr() as *mut c_void,
                needed_usize as u32,
                &mut returned,
            )
        };
        if status < 0 {
            return None;
        }
        let us: RemoteUnicodeString = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const RemoteUnicodeString) };
        let len = us.length as usize;
        if len == 0 || len % 2 != 0 || len > us.maximum_length as usize || len > MAX_COMMAND_LINE_BYTES {
            return None;
        }
        let start = buf.as_ptr() as usize;
        let end = start.checked_add(buf.len())?;
        let ptr = us.buffer as usize;
        let ptr_end = ptr.checked_add(len)?;
        if ptr < start || ptr_end > end || ptr % 2 != 0 {
            return None;
        }
        let offset = ptr - start;
        let wide: Vec<u16> = buf[offset..offset + len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let mut s = String::from_utf16_lossy(&wide);
        while s.ends_with('\0') {
            s.pop();
        }
        (!s.is_empty()).then_some(s)
    }

    pub(super) fn split_command_line(s: &str) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if i >= chars.len() {
                break;
            }
            let mut cur = String::new();
            let mut started = false;
            let mut quoted = false;
            while i < chars.len() {
                let c = chars[i];
                if !quoted && (c == ' ' || c == '\t') {
                    break;
                }
                if c == '\\' {
                    let mut count = 0;
                    while i < chars.len() && chars[i] == '\\' {
                        count += 1;
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == '"' {
                        for _ in 0..count / 2 {
                            cur.push('\\');
                        }
                        if count % 2 == 1 {
                            cur.push('"');
                        } else {
                            quoted = !quoted;
                        }
                        i += 1;
                    } else {
                        for _ in 0..count {
                            cur.push('\\');
                        }
                    }
                    started = true;
                } else if c == '"' {
                    if quoted && i + 1 < chars.len() && chars[i + 1] == '"' {
                        cur.push('"');
                        i += 2;
                    } else {
                        quoted = !quoted;
                        i += 1;
                    }
                    started = true;
                } else {
                    cur.push(c);
                    i += 1;
                    started = true;
                }
            }
            if started || !cur.is_empty() {
                out.push(cur);
            }
        }
        out
    }

    fn inspect(pid: u32, want_args: bool) -> Inspection {
        let mut info = Inspection::default();
        let Some(limited) = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return info;
        };
        info.exe = process_image_path(limited.0).map(PathBuf::from);
        if want_args {
            if let Some(raw) = command_line(limited.0) {
                let args = split_command_line(&raw);
                if !args.is_empty() {
                    info.args = Some(args);
                }
            }
        }
        if let Some(vm) = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ) {
            let (cwd, env) = read_process_parameters(vm.0, is_wow64(vm.0));
            info.cwd = cwd;
            info.env = env;
        }
        info
    }

    pub fn try_list() -> Option<Vec<Proc>> {
        let entries = snapshot_entries()?;
        let mut out = Vec::new();
        for entry in entries {
            if entry.pid == 0 || entry.pid == 4 || entry.pid > i32::MAX as u32 {
                continue;
            }
            let name = if entry.name.is_empty() {
                let Some(name) = image_name(entry.pid) else { continue };
                name
            } else {
                entry.name
            };
            if name.is_empty() || matches!(name.as_str(), "system" | "system idle process") {
                continue;
            }
            let known = wants_args(&name);
            let needs_env = matches!(name.as_str(), "cargo" | "cargo-nextest");
            let readable = |info: &Inspection| {
                !known
                    || (info.cwd.is_some() && info.args.is_some() && (!needs_env || info.env.is_some()))
            };
            let mut info = inspect(entry.pid, known);
            // A vanishing process, or one whose PEB is briefly unreadable, must not turn the
            // whole process list into "unknown"; retry a couple of times before failing closed.
            for _ in 0..2 {
                if readable(&info) || !process_alive(entry.pid) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                info = inspect(entry.pid, known);
            }
            if !readable(&info) {
                if !process_alive(entry.pid) {
                    continue;
                }
                return None;
            }
            if known {
                let Some(cwd) = info.cwd else {
                    if !process_alive(entry.pid) {
                        continue;
                    }
                    return None;
                };
                let Some(args) = info.args else {
                    if !process_alive(entry.pid) {
                        continue;
                    }
                    return None;
                };
                let env = match info.env {
                    Some(e) => e,
                    None if needs_env => {
                        if !process_alive(entry.pid) {
                            continue;
                        }
                        return None;
                    }
                    None => vec![],
                };
                let mut p = Proc::with_args(entry.pid as i32, &name, &cwd, &args, &env);
                p.exe = info.exe;
                out.push(p);
            } else {
                let cwd = info.cwd.unwrap_or_default();
                let mut p = Proc::bare(entry.pid as i32, &name, &cwd);
                p.exe = info.exe;
                out.push(p);
            }
        }
        Some(out)
    }
}

#[cfg(not(any(unix, windows)))]
pub fn try_list() -> Option<Vec<Proc>> {
    None
}

pub fn is_build_tool(name: &str, extra: &[String]) -> bool {
    let normalized = normalize_exe_name(name);
    let name = normalized.as_str();
    if BUILD_TOOLS.iter().any(|t| *t == name) || extra.iter().any(|t| t == name) {
        return true;
    }
    #[cfg(windows)]
    if WINDOWS_BUILD_TOOLS.contains(&name) {
        return true;
    }
    false
}

pub fn is_presence(name: &str) -> bool {
    let normalized = normalize_exe_name(name);
    PRESENCE.iter().any(|t| *t == normalized)
}

/// Whether a running process's reported name is the one a rule, guard or hint expects.
/// Windows reports lowercased image names without `.exe`; rules keep their usual spelling.
pub fn name_matches(process: &str, expected: &str) -> bool {
    #[cfg(windows)]
    {
        windows_tool_name(process) == windows_tool_name(expected)
    }
    #[cfg(not(windows))]
    {
        process == expected
    }
}

/// A process whose program file is `path` or lies inside it: deleting it breaks that process
/// the next time it starts the program again (a CLI spawning itself, a version the installer
/// moved past while a session kept running), and frees nothing until it exits.
#[cfg(unix)]
pub fn running_from<'a>(procs: &'a [Proc], path: &std::path::Path) -> Option<&'a Proc> {
    use std::os::unix::ffi::OsStrExt;
    // Bytes, not Path::starts_with: this runs for every item against every process, and
    // comparing component by component cost 0.6 s a scan.
    let dir = path.as_os_str().as_bytes();
    let dir = dir.strip_suffix(b"/").unwrap_or(dir);
    procs.iter().find(|p| {
        p.exe.as_ref().is_some_and(|e| {
            let e = e.as_os_str().as_bytes();
            e.starts_with(dir) && (e.len() == dir.len() || e[dir.len()] == b'/')
        })
    })
}

#[cfg(not(unix))]
pub fn running_from<'a>(procs: &'a [Proc], path: &std::path::Path) -> Option<&'a Proc> {
    procs.iter().find(|p| p.exe.as_ref().is_some_and(|e| path_starts_with(e, path)))
}

/// Build processes working inside `path` or naming a path inside it.
pub fn builds_inside<'a>(procs: &'a [Proc], path: &std::path::Path, extra: &[String]) -> Vec<&'a Proc> {
    procs
        .iter()
        .filter(|p| (p.works_in(path) || p.names(path)) && is_build_tool(&p.tool, extra))
        .collect()
}

/// Names of agents, editors and shells working inside `path`.
pub fn presence_inside(procs: &[Proc], path: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = procs
        .iter()
        .filter(|p| path_starts_with(&p.cwd, path) && is_presence(&p.name))
        .map(|p| p.name.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(all(test, windows))]
mod windows_verbatim_tests {
    use super::*;

    #[test]
    fn running_from_compares_verbatim_and_plain_windows_paths() {
        let p = Proc {
            exe: Some(PathBuf::from(r"C:\Tools\proj\node_modules\.bin\cli.exe")),
            ..Proc::bare(7, "node", Path::new(r"C:\Tools\proj\node_modules\sub"))
        };
        let procs = [p];
        let verbatim = Path::new(r"\\?\C:\Tools\proj\node_modules");
        assert!(running_from(&procs, verbatim).is_some());
        assert!(running_from(&procs, Path::new(r"C:\Tools\proj\node_modules")).is_some());
        assert!(running_from(&procs, Path::new(r"C:\Tools\proj\other")).is_none());
        assert!(procs[0].works_in(verbatim), "plain cwd vs verbatim item path");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn running_from_matches_whole_path_components() {
        let p = Proc { exe: Some(PathBuf::from("/u/.local/share/claude/versions/2.1.308")), ..Proc::bare(7, "claude", Path::new("/")) };
        let procs = [p];
        for hit in ["/u/.local/share/claude/versions/2.1.308", "/u/.local/share/claude/versions", "/u/.local/share/claude/versions/"] {
            assert!(running_from(&procs, Path::new(hit)).is_some(), "{hit}");
        }
        for miss in ["/u/.local/share/claude/versions/2.1.30", "/u/.local/share/claude/versions/2.1.3080", "/u/other"] {
            assert!(running_from(&procs, Path::new(miss)).is_none(), "{miss}");
        }
    }

    fn proc_(name: &str, cwd: &str, args: &[&str]) -> Proc {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        Proc::with_args(1, name, Path::new(cwd), &args, &[])
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    const K: &str = "/r";
    fn touches(p: &Proc, item: &str, scope: Option<&Scope>) -> bool {
        build_touches(p, Path::new(item), Some(Path::new(K)), scope)
    }
    fn rust() -> Scope<'static> {
        Scope { rule: "rust.target", tools: vec!["cargo", "rustc"], isolated: false, nested: false }
    }
    fn swift() -> Scope<'static> {
        Scope { rule: "swift.build", tools: vec!["swift-build", "swift-frontend"], isolated: true, nested: false }
    }
    fn dd() -> Scope<'static> {
        Scope { rule: "xcode.custom-derived-data", tools: vec!["xcodebuild", "swift-frontend"], isolated: false, nested: false }
    }
    fn legacy() -> Scope<'static> {
        Scope { rule: "xcode.legacy-build", tools: vec!["xcodebuild", "swift-frontend"], isolated: false, nested: false }
    }
    fn dist() -> Scope<'static> {
        Scope { rule: "node.dist", tools: vec!["npm", "vite", "tsc"], isolated: false, nested: false }
    }

    #[test]
    fn args_resolve_paths_and_pin_by_tool() {
        let p = proc_("xcodebuild", "/r/apple", &["xcodebuild", "-project", "Inline.xcodeproj", "-derivedDataPath", "../.dd", "build"]);
        assert_eq!(p.pin, Pin::Rules(DERIVED_DATA_PIN));
        assert!(p.paths.contains(Path::new("/r/.dd")));
        assert!(p.args_known);
        let p = proc_("rustc", "/r", &["rustc", "-L", "dependency=/r/target/debug/deps", "--out-dir=/r/target/debug/deps"]);
        assert_eq!(p.pin, Pin::All);
        assert!(p.paths.contains(Path::new("/r/target/debug/deps")));
        let p = proc_("cargo", "/r", &["cargo", "build"]);
        assert_eq!(p.pin, Pin::None);
        assert!(p.paths.is_empty());
        // `-o` pins compilers, not make or uv.
        assert_eq!(proc_("make", "/r", &["make", "-o", "/tmp/x"]).pin, Pin::None);
        assert_eq!(proc_("uv", "/r", &["uv", "pip", "compile", "-o", "req.txt"]).pin, Pin::None);
        assert_eq!(proc_("clang", "/r", &["clang", "-c", "a.c", "-o", "build/a.o"]).pin, Pin::All);
        // Build settings on the command line, relative or absolute.
        let p = proc_("xcodebuild", "/r/apple", &["xcodebuild", "SYMROOT=build", "OBJROOT=/r/obj"]);
        assert!(p.names(Path::new("/r/apple/build")) && p.names(Path::new("/r/obj")));
        // Compilers' arguments are all paths: `-isystem vendor`.
        let p = proc_("clang", "/r", &["clang", "-isystem", "vendor", "-c", "a.c", "-o", "a.o"]);
        assert!(p.names(Path::new("/r/vendor")));
    }

    #[test]
    fn derived_data_build_keeps_only_its_own_folder_in_a_shared_cache() {
        // `bun run check` in the main checkout builds into one folder of a cache that holds
        // a DerivedData folder per worktree and platform.
        let cache = "/h/.cache/inline-check/derived-data";
        let p = proc_("xcodebuild", "/r/apple", &["xcodebuild", "-project", "Inline.xcodeproj", "-derivedDataPath", "/h/.cache/inline-check/derived-data/8a558d94-ios", "build"]);
        let own = format!("{}/8a558d94-ios", cache);
        let gone_worktree = format!("{}/3f2e1d0c-ios", cache);
        let other_platform = format!("{}/8a558d94-macos", cache);
        let busy = |item: &str| builds_inside(std::slice::from_ref(&p), Path::new(item), &[]).len() == 1;
        assert!(busy(&own));
        assert!(!busy(&gone_worktree) && !busy(&other_platform));
        // The cache folder holds the running build: cleaning it would remove that too.
        assert!(busy("/h/.cache/inline-check"));
        // Linked to its checkout, a sibling stays free: the build said where its DerivedData goes.
        assert!(!touches(&p, &other_platform, Some(&dd())));
        assert!(touches(&p, &own, Some(&dd())));
    }

    #[test]
    fn env_target_dir_pins_cargo() {
        let env = vec![("CARGO_TARGET_DIR".to_string(), "/shared/target".to_string())];
        let p = Proc::with_args(1, "cargo", Path::new("/r"), &s(&["cargo", "build"]), &env);
        assert!(p.pins("rust.target") && p.names(Path::new("/shared/target")));
        assert!(!touches(&p, "/r/target", Some(&rust())));
    }

    #[test]
    fn response_files_are_read_like_a_shell() {
        let dir = std::env::temp_dir().join(format!("poo-procs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rsp = dir.join("args.resp");
        std::fs::write(&rsp, "-c \"/r/My App/a.swift\"\n-I '/r/My App/ios/Pods/Headers'\n-output-file-map /dd/Build/x.json\n").unwrap();
        let p = proc_("swift-frontend", "/r", &["swift-frontend", &format!("@{}", rsp.display())]);
        assert_eq!(p.pin, Pin::All);
        assert!(p.args_known);
        assert!(p.names(Path::new("/r/My App/ios/Pods")));
        assert!(p.paths.contains(Path::new("/dd/Build/x.json")));
        // A response file that cannot be read leaves the arguments unknown.
        let p = proc_("swift-frontend", "/r", &["swift-frontend", "@/nonexistent/args.resp"]);
        assert!(!p.args_known);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(split_response(r#"a "b c" 'd e' f\ g"#), s(&["a", "b c", "d e", "f g"]));
        // Linker rpaths are not response files.
        let p = proc_("ld", "/r", &["ld", "-rpath", "@executable_path/../Frameworks", "-o", "/dd/App"]);
        assert!(p.args_known && p.pin == Pin::All);
    }

    #[test]
    fn interpreters_resolve_to_the_tool_they_run() {
        let t = |name: &str, args: &[&str]| resolve_tool(name, &s(args));
        assert_eq!(t("node", &["node", "/usr/local/lib/node_modules/npm/bin/npm-cli.js", "install"]), "npm");
        assert_eq!(t("node", &["node", "--max-old-space-size=4096", "/r/node_modules/vite/bin/vite.js", "build"]), "vite");
        assert_eq!(t("node", &["node", "--conditions", "development", "/r/node_modules/vite/bin/vite.js"]), "vite");
        assert_eq!(t("node", &["node", "--inspect-port", "9229", "/r/node_modules/.bin/tsc"]), "tsc");
        assert_eq!(t("node", &["node", "/r/node_modules/webpack-cli/bin/cli.js"]), "webpack");
        assert_eq!(t("node", &["node", "/r/node_modules/@rspack/cli/bin/cli.js"]), "rspack");
        assert_eq!(t("node", &["node", "/r/.yarn/releases/yarn-4.1.0.cjs", "install"]), "yarn");
        assert_eq!(t("node", &["node", "-r", "ts-node/register", "/r/node_modules/next/dist/bin/next", "build"]), "next");
        assert_eq!(t("ruby", &["ruby", "/usr/local/bin/pod", "install"]), "pod");
        assert_eq!(t("python3", &["python3", "-m", "pip", "install", "-e", "."]), "pip");
        assert_eq!(t("python3", &["python3", "-X", "utf8", "/r/.venv/bin/poetry", "install"]), "poetry");
        assert_eq!(t("Python", &["/usr/bin/python3", "/r/.venv/bin/poetry", "install"]), "poetry");
        assert_eq!(t("java", &["java", "-cp", "/x/gradle-launcher-8.jar", "org.gradle.launcher.daemon.bootstrap.GradleDaemon"]), "gradle");
        assert_eq!(t("java", &["java", "-classpath", "/m/boot/plexus-classworlds.jar", "org.codehaus.plexus.classworlds.launcher.Launcher"]), "mvn");
        assert_eq!(t("bash", &["bash", "./gradlew", "assembleDebug"]), "gradlew");
        assert_eq!(t("sh", &["sh", "./mvnw", "package"]), "mvn");
        assert_eq!(t("bun", &["bun", "install"]), "bun-install");
        // Not a tool poo knows: stays the interpreter, which is presence, not a build.
        assert_eq!(t("zsh", &["-zsh"]), "zsh");
        assert_eq!(t("bash", &["bash", "-c", "cargo build"]), "bash");
        assert_eq!(t("node", &["node"]), "node");
        // Cross and versioned compilers.
        assert_eq!(t("arm-none-eabi-gcc", &[]), "gcc");
        assert_eq!(t("x86_64-linux-gnu-g++", &[]), "g++");
        assert_eq!(t("clang-18", &[]), "clang");
        assert_eq!(t("swift-frontend", &[]), "swift-frontend");
        assert_eq!(t("cargo-nextest", &[]), "cargo-nextest");
        assert_eq!(t("next-server", &[]), "next-server");
    }

    #[test]
    fn flags_point_at_the_folders_a_build_works_on() {
        let p = proc_("cargo", "/home", &["cargo", "build", "--manifest-path", "/r/crates/a/Cargo.toml"]);
        assert!(p.dirs.contains(&PathBuf::from("/r/crates/a")));
        assert!(touches(&p, "/r/target", Some(&rust())));
        let p = proc_("make", "/home", &["make", "-C", "/r/native"]);
        assert!(p.works_in(Path::new("/r/native")));
        let p = proc_("xcodebuild", "/home", &["xcodebuild", "-workspace", "/r/ios/App.xcworkspace", "-scheme", "App"]);
        assert!(build_touches(&p, Path::new("/r/ios"), None, None));
    }

    #[test]
    fn named_paths_always_count() {
        let p = proc_("swift-frontend", "/r/apple", &["swift-frontend", "-o", "/r/apple/Kit/.build/out/a.o"]);
        assert!(build_touches(&p, Path::new("/r/apple/Kit/.build"), None, None));
        assert!(!build_touches(&p, Path::new("/r/apple/UI/.build"), None, None));
        let p = proc_("cargo", "/r/target/x", &["cargo"]);
        assert!(build_touches(&p, Path::new("/r/target"), None, None));
    }

    #[test]
    fn a_pin_frees_only_other_copies_of_what_it_names() {
        let p = proc_("xcodebuild", "/r", &["xcodebuild", "-derivedDataPath", ".dd-mac-agent"]);
        assert!(touches(&p, "/r/.dd-mac-agent", Some(&dd())));
        assert!(!touches(&p, "/r/.dd-ios-main", Some(&dd())));
        // -derivedDataPath says nothing about a SYMROOT the project sets.
        assert!(touches(&p, "/r/apple/build", Some(&legacy())));
        // Compilers name every output.
        let sf = proc_("swift-frontend", "/r/apple", &["swift-frontend", "-o", "/dd/a.o"]);
        assert!(!touches(&sf, "/r/apple/Kit/.build", Some(&swift())));
    }

    #[test]
    fn other_toolchains_output_stays_in_use() {
        // Xcode may link a Rust staticlib from target/; go:embed may read web/dist.
        let xb = proc_("xcodebuild", "/r/apple", &["xcodebuild", "-scheme", "App", "-derivedDataPath", "/dd"]);
        assert!(touches(&xb, "/r/target", Some(&rust())));
        let go = proc_("go", "/r/server", &["go", "build", "./..."]);
        assert!(touches(&go, "/r/web/dist", Some(&dist())));
        // Compilers too: Xcode.app builds run them without xcodebuild.
        let sf = proc_("swift-frontend", "/r/apple", &["swift-frontend", "-o", "/dd/a.o"]);
        assert!(touches(&sf, "/r/target", Some(&rust())));
    }

    #[test]
    fn dependencies_caches_and_unknowns_stay_in_use() {
        let sf = proc_("swift-frontend", "/r/ios", &["swift-frontend", "-o", "/dd/a.o"]);
        assert!(touches(&sf, "/r/node_modules", None));
        let bare = Proc::bare(1, "clang", Path::new("/r/ios"));
        assert!(!bare.args_known);
        assert!(touches(&bare, "/r/ios/Pods", None));
        // Unknown arguments: no scoping even for its own output.
        assert!(touches(&bare, "/r/.dd-x", Some(&dd())));
    }

    #[test]
    fn swiftpm_output_guard_matches_parent_from_subdirectory() {
        let output = Scope { rule: "swift.build-output", nested: true, ..swift() };
        for args in [vec!["swift-build"], vec!["swift-build", "--package-path", "/r/apple/Kit"], vec!["swift-build", "--scratch-path", "/r/apple/Kit/.build"]] {
            let p = proc_("swift-build", "/r/apple/Kit/Sources/Foo", &args);
            assert!(touches(&p, "/r/apple/Kit/.build/out", Some(&output)), "{args:?}");
        }
        let p = proc_("swift-build", "/r/apple/Kit/Sources/Foo", &["swift-build", "--scratch-path", "/r/elsewhere"]);
        assert!(!touches(&p, "/r/apple/Kit/.build/out", Some(&output)));
    }

    #[test]
    fn isolated_stacks_keep_sibling_packages_apart() {
        let b = proc_("swift-build", "/r/apple/Kit", &["swift-build"]);
        assert!(touches(&b, "/r/apple/Kit/.build", Some(&swift())));
        assert!(!touches(&b, "/r/apple/UI/.build", Some(&swift())));
        let root = proc_("swift-build", "/r", &["swift-build"]);
        assert!(touches(&root, "/r/apple/UI/.build", Some(&swift())));
        let cargo = proc_("cargo", "/r/crates/a", &["cargo", "build"]);
        assert!(touches(&cargo, "/r/target", Some(&rust())));
        // Not isolated: node workspaces read their siblings' dist.
        let vite = proc_("node", "/r/apps/web", &["node", "/r/node_modules/vite/bin/vite.js", "build"]);
        assert!(touches(&vite, "/r/packages/ui/dist", Some(&dist())));
    }

    #[test]
    fn tools_that_run_anything_keep_the_whole_checkout() {
        let m = proc_("make", "/r/native", &["make"]);
        assert!(touches(&m, "/r/target", Some(&rust())));
        assert!(touches(&m, "/r/apple/UI/.build", Some(&swift())));
        let turbo = proc_("turbo", "/r/apps/web", &["turbo", "build"]);
        assert!(touches(&turbo, "/r/packages/ui/dist", Some(&dist())));
    }

    #[test]
    fn stack_tools_are_checked() {
        assert!(check_stack_tool("cargo").is_ok());
        for bad in ["node", "zsh", "python3", "claude", "make", "turbo", ""] {
            assert!(check_stack_tool(bad).is_err(), "{}", bad);
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn proc_(name: &str, cwd: &str, args: &[&str]) -> Proc {
        Proc::with_args(1, name, Path::new(cwd), &s(args), &[])
    }

    #[test]
    fn windows_names_and_tool_tables_are_normalized() {
        assert_eq!(windows_tool_name("CARGO.EXE"), "cargo");
        assert_eq!(windows_tool_name(r"C:\Windows\System32\cmd.exe"), "cmd");
        assert_eq!(resolve_tool("cl.exe", &s(&["cl.exe", "/c", "a.cpp"])), "cl");
        assert_eq!(resolve_tool("MSBuild.exe", &s(&["MSBuild.exe"])), "msbuild");
        assert_eq!(resolve_tool("dotnet.exe", &s(&["dotnet.exe", "build"])), "dotnet");
        assert_eq!(resolve_tool("cargo.exe", &s(&["cargo.exe", "build"])), "cargo");
        assert_eq!(
            resolve_tool(
                "node.exe",
                &s(&["node.exe", r"C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js", "install"])
            ),
            "npm"
        );
        assert_eq!(resolve_tool("node.exe", &s(&["node.exe", "../../npm/bin/npm-cli.js", "install"])), "npm");
        assert_eq!(resolve_tool("py.exe", &s(&["py.exe", "-3", "-m", "pip", "install"])), "pip");
        assert_eq!(resolve_tool("cmd.exe", &s(&["cmd.exe", "/C", "cargo", "build"])), "cmd");
        assert_eq!(
            resolve_tool("powershell.exe", &s(&["powershell.exe", "-Command", "cargo build"])),
            "powershell"
        );
        assert_eq!(
            resolve_tool("pwsh.exe", &s(&["pwsh.exe", "-NoProfile", "-File", r"C:\repo\npm.ps1"])),
            "npm"
        );
        let args = windows_impl::split_command_line(r#""C:\Program Files\nodejs\node.exe" "C:\repo\npm-cli.js" install"#);
        assert_eq!(args, s(&[r"C:\Program Files\nodejs\node.exe", r"C:\repo\npm-cli.js", "install"]));
        assert_eq!(resolve_tool("node.exe", &args), "npm");
        assert_eq!(split_response(r#"-I "C:\Repo\My App\headers""#), s(&["-I", r"C:\Repo\My App\headers"]));

        for tool in [
            "cl", "link", "lib", "clang-cl", "msbuild", "dotnet", "cmake", "ninja", "nmake", "vcpkg",
            "gradlew", "gradle", "rustc", "cargo", "npm", "pnpm", "yarn",
        ] {
            assert!(is_build_tool(tool, &[]), "{}", tool);
        }
        assert!(is_build_tool("Cl.exe", &[]));
        for tool in ["node", "python", "py", "pwsh", "powershell", "cmd"] {
            assert!(is_presence(tool), "{}", tool);
            assert!(check_stack_tool(tool).is_err(), "{}", tool);
        }
        assert!(is_presence("PowerShell.exe"));
        assert!(check_stack_tool("cl").is_ok());
    }

    #[test]
    fn msvc_arguments_name_directories() {
        let p = proc_(
            "msbuild.exe",
            r"C:\Repo",
            &["MSBuild.exe", r"/p:BaseIntermediateOutputPath=C:\Repo\obj\", r"/p:BaseOutputPath=C:\Repo\bin\"],
        );
        assert_eq!(p.tool, "msbuild");
        assert!(p.names(Path::new(r"c:\repo\obj")));
        assert!(p.names(Path::new(r"c:\repo\bin")));
        assert!(p.works_in(Path::new(r"c:\repo\obj")));

        let p = proc_(
            "dotnet.exe",
            r"C:\Repo",
            &["dotnet.exe", "build", "--target-dir", r"C:\Repo\target", "--out-dir", r"C:\Repo\out"],
        );
        assert!(p.names(Path::new(r"c:\repo\target")) && p.names(Path::new(r"c:\repo\out")));

        let p = proc_("cl.exe", r"C:\Repo", &["cl.exe", r"/Fe:bin\app.exe", r"/Foobj\", "a.cpp"]);
        assert!(p.names(Path::new(r"c:\repo\bin\app.exe")));
        assert!(p.works_in(Path::new(r"c:\repo\bin")));
        assert!(p.names(Path::new(r"c:\repo\obj")));

        let p = proc_("link.exe", r"C:\Repo", &["link.exe", r"/OUT:C:\Repo\bin\app.exe"]);
        assert!(p.names(Path::new(r"c:\repo\bin\app.exe")));

        let p = proc_("make", r"C:\Repo", &["make", "/C", r"C:\Repo\native"]);
        assert!(p.works_in(Path::new(r"c:\repo\native")));

        let p = proc_("cargo.exe", r"C:\Repo", &["cargo.exe", "build", "--target-dir", r"C:\Repo\SharedTarget"]);
        assert!(p.names(Path::new(r"c:\repo\sharedtarget")));
    }

    #[test]
    fn windows_paths_compare_separators_and_case() {
        let p = Proc::bare(1, "cargo", Path::new(r"c:\repo\target\debug"));
        assert!(p.works_in(Path::new(r"C:\Repo")));
        assert!(p.works_in(Path::new("C:/Repo")));
        let p = proc_("cargo.exe", r"C:\Repo", &["cargo.exe", "--target-dir", r"C:\Repo\Target"]);
        assert!(p.names(Path::new(r"c:\repo\target")));
        assert!(p.names(Path::new("c:/repo")));
        assert!(!p.names(Path::new("c:/repo/other")));
        let p = Proc::bare(1, "codex", Path::new(r"c:\repo\sub"));
        assert_eq!(presence_inside(&[p.clone()], Path::new(r"C:\Repo")), vec!["codex"]);
        assert!(p.works_in(Path::new(r"c:\repo\sub")));
    }

    #[test]
    fn unreadable_build_tool_fails_closed_but_apps_stay_bare() {
        assert!(unreadable_known_build_tool_is_unknown("msbuild.exe", false, true));
        assert!(unreadable_known_build_tool_is_unknown("msbuild", true, false));
        assert!(unreadable_known_build_tool_is_unknown("node.exe", false, false));
        assert!(!unreadable_known_build_tool_is_unknown("msbuild", true, true));
        assert!(!unreadable_known_build_tool_is_unknown("explorer.exe", false, false));
        assert!(!unreadable_known_build_tool_is_unknown("chrome", false, false));
    }

    #[test]
    fn rule_app_names_match_windows_process_names_case_insensitively() {
        assert!(name_matches("chrome", "Chrome"));
        assert!(name_matches("codex", "Codex"));
        assert!(name_matches("cursor", "Cursor.exe"));
        assert!(!name_matches("chrome", "Chromium"));
    }

    #[test]
    fn a_running_wow64_interpreter_does_not_make_the_process_list_unknown() {
        let exe = Path::new(r"C:\Windows\SysWOW64\WindowsPowerShell\v1.0\powershell.exe");
        if !exe.is_file() {
            return;
        }
        let cwd = std::env::temp_dir().join(format!("poo-wow64-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&cwd).unwrap();
        let mut child = std::process::Command::new(exe)
            .current_dir(&cwd)
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 3"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let listed = try_list();
        let pid = child.id();
        let _ = child.kill();
        let _ = child.wait();
        let listed = listed.expect("a readable 32-bit interpreter must not make the process list unknown");
        let entry = listed
            .iter()
            .find(|p| p.pid as u32 == pid)
            .expect("the 32-bit interpreter was not listed");
        assert!(entry.works_in(&cwd), "its cwd was not read: {:?}", entry.cwd);
        let _ = std::fs::remove_dir_all(&cwd);
    }

    #[test]
    fn vanished_processes_are_not_mistaken_for_unreadable_builds() {
        assert!(windows_impl::process_alive(std::process::id()));
        let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| r"C:\Windows\System32\cmd.exe".into());
        let mut child = std::process::Command::new(comspec)
            .args(["/C", "exit", "0"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let _ = child.wait();
        assert!(!windows_impl::process_alive(pid));
    }
}
