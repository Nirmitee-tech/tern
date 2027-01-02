//! The icon shown beside a file or folder, picked from its name. They are Material Icon Theme's, a part of the set
//! (`assets/file-icons`), in their own colours: those are what people know a file's type by, so they aren't theme
//! tokens. Compiled in; each is turned into a picture when a row first shows it.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme;

/// An icon's name, as its file in `assets/file-icons` is named.
pub type Name = &'static str;

pub const FOLDER: Name = "folder";
pub const FOLDER_OPEN: Name = "folder-open";
pub const FILE: Name = "file";

/// Too pale on a light theme, each with the one that stands in there.
const PALE: [(Name, Name); 7] = [
    ("bun", "bun-light"),
    ("copilot", "copilot-light"),
    ("cursor", "cursor-light"),
    ("deno", "deno-light"),
    ("next", "next-light"),
    ("pnpm", "pnpm-light"),
    ("toml", "toml-light"),
];

/// Each icon, then the endings, whole names and beginnings of names it is for, all in lowercase. A name or ending
/// listed twice is a compiler warning.
macro_rules! icons {
    ($($icon:literal [$($ending:literal)*] [$($name:literal)*] [$($start:literal)*])*) => {
        #[cfg(test)]
        const ALL: &[Name] = &[$($icon),*];

        fn by_name(name: &str) -> Option<Name> {
            match name {
                $($($name => Some($icon),)*)*
                _ => None,
            }
        }

        fn by_ending(ending: &str) -> Option<Name> {
            match ending {
                $($($ending => Some($icon),)*)*
                _ => None,
            }
        }

        const STARTS: &[(&str, Name)] = &[$($(($start, $icon),)*)*];

        fn svg_of(icon: &str) -> Option<&'static [u8]> {
            match icon {
                $($icon => Some(include_bytes!(concat!("../assets/file-icons/", $icon, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons! {
    "folder" [] [] []
    "folder-open" [] [] []
    "file" [] [] []

    // Stand-ins on a light theme
    "bun-light" [] [] []
    "copilot-light" [] [] []
    "cursor-light" [] [] []
    "deno-light" [] [] []
    "next-light" [] [] []
    "pnpm-light" [] [] []
    "toml-light" [] [] []

    // Languages
    "assembly" ["asm" "nasm" "s"] [] []
    "astro" ["astro"] [] ["astro.config."]
    "c" ["c"] [] []
    "clojure" ["clj" "cljs" "cljc" "edn"] [] []
    "console" ["sh" "bash" "zsh" "fish" "ksh" "csh" "bat" "cmd" "awk" "nu"] [".bashrc" ".bash_profile" ".profile" ".zshrc" ".zshenv" ".zprofile" ".envrc" "commit-msg" "pre-commit" "pre-push"] []
    "cpp" ["cpp" "cc" "cxx" "c++" "ipp" "tpp" "ixx" "cppm"] [] []
    "csharp" ["cs" "csx"] [] []
    "css" ["css"] [] []
    "dart" ["dart"] [] []
    "elixir" ["ex" "exs" "eex" "heex" "leex"] [] []
    "erlang" ["erl" "hrl"] [] []
    "fsharp" ["fs" "fsx" "fsi" "fsproj"] [] []
    "go" ["go"] [] []
    "groovy" ["groovy"] ["jenkinsfile"] []
    "h" ["h"] [] []
    "handlebars" ["hbs" "handlebars" "mustache"] [] []
    "haskell" ["hs" "lhs" "cabal"] [] []
    "hpp" ["hpp" "hh" "hxx" "inl"] [] []
    "html" ["html" "htm" "xhtml" "shtml"] [] []
    "java" ["java" "jsp"] [] []
    "javascript" ["js" "mjs" "cjs"] [] []
    "julia" ["jl"] [] []
    "kotlin" ["kt" "kts"] [] []
    "less" ["less"] [] []
    "lua" ["lua"] [] []
    "nix" ["nix"] [] []
    "objective-c" ["m"] [] []
    "objective-cpp" ["mm"] [] []
    "ocaml" ["ml" "mli"] [] []
    "perl" ["pl" "pm"] [] []
    "php" ["php" "phtml"] [] []
    "powershell" ["ps1" "psm1" "psd1"] [] []
    "python" ["py" "pyi" "pyw" "pyx"] [] []
    "python-misc" ["pyc" "whl"] ["pyproject.toml" "setup.cfg" "pipfile" ".python-version" "manifest.in" "py.typed" "requirements.txt" "requirements-dev.txt"] []
    "r" ["r" "rmd"] [] []
    "react" ["jsx"] [] []
    "react-ts" ["tsx"] [] []
    "ruby" ["rb" "erb" "rake" "gemspec" "podspec" "ru"] ["rakefile" "podfile" "brewfile" ".ruby-version"] []
    "rust" ["rs" "ron"] ["cargo.toml"] []
    "sass" ["scss" "sass"] [] []
    "scala" ["scala" "sc" "sbt"] [] []
    "solidity" ["sol"] [] []
    "svelte" ["svelte"] [] ["svelte.config."]
    "swift" ["swift"] [] []
    "typescript" ["ts" "mts" "cts"] [] []
    "typescript-def" ["d.ts" "d.mts" "d.cts"] [] []
    "vue" ["vue"] [] []
    "webassembly" ["wasm" "wat"] [] []
    "zig" ["zig" "zon"] [] []

    // Tests
    "test-js" ["test.js" "test.mjs" "test.cjs" "spec.js" "spec.mjs" "spec.cjs"] [] []
    "test-jsx" ["test.jsx" "test.tsx" "spec.jsx" "spec.tsx"] [] []
    "test-ts" ["test.ts" "test.mts" "test.cts" "spec.ts" "spec.mts" "spec.cts"] [] []

    // Data and text
    "database" ["sql" "db" "sqlite" "sqlite3" "psql" "pgsql"] [] []
    "diff" ["diff" "patch"] [] []
    "document" ["txt"] [] []
    "graphql" ["graphql" "gql"] [] [".graphqlrc"]
    "hex" ["bin" "dat" "hex"] [] []
    "json" ["json" "jsonc" "json5" "jsonl" "ndjson" "geojson" "webmanifest"] [] []
    "jupyter" ["ipynb"] [] []
    "log" ["log"] [] []
    "markdown" ["md" "markdown" "rst"] [] []
    "mdx" ["mdx"] [] []
    "prisma" ["prisma"] [] []
    "proto" ["proto"] [] []
    "settings" ["ini" "conf" "cfg" "config" "properties"] [".editorconfig"] []
    "tex" ["tex" "ltx" "cls" "sty" "bib"] [] []
    "toml" ["toml"] [] []
    "xml" ["xml" "plist" "xsd" "xsl" "xslt" "entitlements"] [] []
    "yaml" ["yml" "yaml"] [] []

    // Pictures, sound and documents
    "audio" ["mp3" "wav" "flac" "aac" "m4a" "aiff" "aif" "opus" "mid"] [] []
    "font" ["ttf" "otf" "woff" "woff2" "eot" "ttc"] [] []
    "image" ["png" "jpg" "jpeg" "gif" "webp" "bmp" "ico" "icns" "tif" "tiff" "avif" "heic"] [] []
    "pdf" ["pdf"] [] []
    "powerpoint" ["ppt" "pptx" "odp"] [] []
    "svg" ["svg"] [] []
    "table" ["csv" "tsv" "xls" "xlsx" "ods" "numbers"] [] []
    "video" ["mp4" "mov" "webm" "mkv" "avi" "m4v" "mpg" "mpeg" "ogv"] [] []
    "word" ["doc" "docx" "odt" "rtf" "pages"] [] []

    // Packed, built and secret
    "certificate" ["crt" "cer" "cert"] [] []
    "exe" ["exe" "msi"] [] []
    "jar" ["jar"] [] []
    "key" ["pem" "key" "pub" "gpg" "asc" "p12" "pfx"] ["id_rsa" "id_ed25519" "id_ecdsa"] []
    "lock" ["lock"] [] []
    "zip" ["zip" "tar" "gz" "tgz" "bz2" "xz" "zst" "7z" "rar" "dmg" "pkg"] [] []

    // Tools, known by a file's whole name
    "agent" [] ["agents.md"] []
    "bun" [] ["bun.lock" "bun.lockb" "bunfig.toml"] []
    "changelog" [] ["changelog" "changelog.md" "changelog.txt" "changes.md"] []
    "claude" [] ["claude.md" "claude.local.md"] []
    "cmake" ["cmake"] ["cmakelists.txt"] []
    "copilot" [] ["copilot-instructions.md"] []
    "cursor" [] [".cursorrules" ".cursorignore"] []
    "deno" [] ["deno.json" "deno.jsonc" "deno.lock"] []
    "docker" ["dockerfile"] ["dockerfile" "containerfile" ".dockerignore"] ["dockerfile." "docker-compose." "compose.y"]
    "eslint" [] [".eslintignore"] ["eslint.config." ".eslintrc"]
    "gemfile" [] ["gemfile" "gemfile.lock"] []
    "gemini" [] ["gemini.md"] []
    "git" [] [".gitignore" ".gitattributes" ".gitmodules" ".gitconfig" ".gitkeep" ".mailmap" ".git-blame-ignore-revs"] []
    "go-mod" [] ["go.mod" "go.sum" "go.work" "go.work.sum"] []
    "gradle" ["gradle" "gradle.kts"] ["gradlew" "gradlew.bat" "gradle.properties"] []
    "jsconfig" [] ["jsconfig.json"] []
    "license" [] ["license" "license.md" "license.txt" "licence" "licence.md" "copying" "notice" "license-mit" "license-apache"] []
    "makefile" ["mk"] ["makefile" "gnumakefile"] []
    "maven" [] ["pom.xml" "mvnw"] []
    "next" [] [] ["next.config."]
    "nodejs" [] ["package.json" "package-lock.json" ".nvmrc" ".node-version"] []
    "npm" [] [".npmrc" ".npmignore"] []
    "pnpm" [] ["pnpm-lock.yaml" "pnpm-workspace.yaml"] []
    "prettier" [] [".prettierignore"] [".prettierrc" "prettier.config."]
    "readme" [] ["readme" "readme.md" "readme.txt" "readme.rst"] []
    "tailwindcss" [] [] ["tailwind.config."]
    "terraform" ["tf" "tfvars" "tfstate"] [".terraform.lock.hcl"] []
    "tsconfig" [] ["tsconfig.json"] ["tsconfig."]
    "tune" ["env"] [".env"] [".env."]
    "uv" [] ["uv.lock" "uv.toml"] []
    "vite" [] [] ["vite.config."]
    "vscode" ["code-workspace" "code-snippets" "vsix"] [".vscodeignore"] []
    "webpack" [] [] ["webpack.config."]
    "yarn" [] ["yarn.lock" ".yarnrc" ".yarnrc.yml"] []
}

/// The icon for a file called `file`: from its whole name, then how it begins, then its longest known ending, so
/// that `app.test.ts` is a test and `index.d.ts` only types.
pub fn of(file: &str) -> Name {
    let name = file.to_lowercase();
    let start = || STARTS.iter().find(|(s, _)| name.starts_with(s)).map(|(_, icon)| *icon);
    let ending = || name.match_indices('.').find_map(|(dot, _)| by_ending(&name[dot + 1..]));
    by_name(&name).or_else(start).or_else(ending).unwrap_or(FILE)
}

/// Draws `icon`.
pub fn icon(icon: Name) -> Img {
    let stand_in = PALE.iter().find(|(pale, _)| *pale == icon && !theme::is_dark());
    let icon = stand_in.map_or(icon, |(_, dark)| *dark);
    img(move |_: &mut Window, cx: &mut App| picture(icon, cx).map(Ok)).size(px(16.)).flex_none()
}

/// The pictures made so far, 4 KB each.
#[derive(Default)]
struct Pictures(HashMap<Name, Arc<RenderImage>>);

impl Global for Pictures {}

/// Made in the frame that first shows it. GPUI would make it in the background, and a row would show without its
/// icon until the next frame.
fn picture(icon: Name, cx: &mut App) -> Option<Arc<RenderImage>> {
    if let Some(made) = cx.try_global::<Pictures>().and_then(|p| p.0.get(icon)) {
        return Some(made.clone());
    }
    let made = cx.svg_renderer().render_single_frame(svg_of(icon)?, 1.).ok()?;
    cx.default_global::<Pictures>().0.insert(icon, made.clone());
    Some(made)
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI's own #[test] macro would replace the standard one.
    use super::{ALL, FILE, FOLDER, FOLDER_OPEN, PALE, STARTS, of, svg_of};
    use gpui_kit::SvgRenderer;
    use std::sync::Arc;

    #[test]
    fn by_type_and_by_name() {
        for (file, icon) in [
            ("main.py", "python"),
            ("app.js", "javascript"),
            ("APP.JS", "javascript"),
            ("a.b.rs", "rust"),
            ("Cargo.toml", "rust"),
            ("rustfmt.toml", "toml"),
            ("Cargo.lock", "lock"),
            ("package.json", "nodejs"),
            ("data.json", "json"),
            ("README.md", "readme"),
            ("notes.md", "markdown"),
            (".gitignore", "git"),
            ("Dockerfile", "docker"),
            ("Dockerfile.dev", "docker"),
            ("compose.yaml", "docker"),
            (".env", "tune"),
            (".env.local", "tune"),
            ("tsconfig.build.json", "tsconfig"),
        ] {
            assert_eq!(of(file), icon, "{file}");
        }
    }

    #[test]
    fn the_longest_ending_wins() {
        assert_eq!(of("app.test.ts"), "test-ts");
        assert_eq!(of("index.d.ts"), "typescript-def");
        assert_eq!(of("build.gradle.kts"), "gradle");
        assert_eq!(of("archive.tar.gz"), "zip");
        assert_eq!(of("v1.2.ts"), "typescript");
    }

    #[test]
    fn any_other_file_is_a_plain_one() {
        for file in ["", ".", "rs", "ts", "file.", "a.unknown", ".hidden", "naïve.ünknown", "日本語"] {
            assert_eq!(of(file), FILE, "{file}");
        }
        assert_eq!(of("日本語.py"), "python");
    }

    #[test]
    fn every_icon_is_a_picture() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for icon in ALL {
            let svg = svg_of(icon).unwrap_or_else(|| panic!("no {icon}"));
            let picture = renderer.render_single_frame(svg, 1.).unwrap_or_else(|e| panic!("{icon}: {e}"));
            // Twice the 16 pixels it takes, for a Retina screen.
            assert_eq!(picture.size(0).width.0, 32, "{icon}");
            assert!(picture.as_bytes(0).is_some_and(|b| b.iter().any(|v| *v != 0)), "{icon} is blank");
        }
        for icon in PALE.iter().flat_map(|(pale, dark)| [pale, dark]).chain([&FOLDER, &FOLDER_OPEN, &FILE]) {
            assert!(ALL.contains(icon), "{icon}");
        }
    }

    #[test]
    fn endings_and_names_are_lowercase() {
        for (start, _) in STARTS {
            assert_eq!(*start, start.to_lowercase());
        }
    }
}
