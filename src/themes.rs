//! The themes Tern comes with: their names and their colours. A theme is a fixed table, so one that isn't in use
//! costs nothing; `theme.rs` holds the colours in use.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::theme::{self, COUNT, Token};

type Palette = [u32; COUNT];

macro_rules! themes {
    ($($id:ident $key:literal $name:literal $dark:literal $palette:expr, $syntax:expr;)*) => {
        /// A theme, in the order they are listed.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ThemeId { $($id),* }

        impl ThemeId {
            pub const ALL: &'static [ThemeId] = &[$(ThemeId::$id),*];

            /// Its name in settings.json.
            pub fn key(self) -> &'static str {
                match self { $(ThemeId::$id => $key),* }
            }

            pub fn name(self) -> &'static str {
                match self { $(ThemeId::$id => $name),* }
            }

            pub fn is_dark(self) -> bool {
                match self { $(ThemeId::$id => $dark),* }
            }

            pub fn palette(self) -> &'static Palette {
                match self { $(ThemeId::$id => { static P: Palette = $palette; &P }),* }
            }

            /// What the editor colours code with; None for the component library's own colours.
            pub fn syntax(self) -> Option<&'static Syntax> {
                match self { $(ThemeId::$id => { static S: Option<Syntax> = $syntax; S.as_ref() }),* }
            }
        }
    };
}

themes! {
    Dark              "dark"                "Dark"                true  theme::DARK,         None;
    Light             "light"               "Light"               false theme::LIGHT,        None;
    Midnight          "midnight"            "Midnight"            true  MIDNIGHT,            Some(CLASSIC);
    HighContrastDark  "high-contrast-dark"  "High contrast dark"  true  HIGH_CONTRAST_DARK,  Some(CLASSIC);
    HighContrastLight "high-contrast-light" "High contrast light" false HIGH_CONTRAST_LIGHT, Some(CLASSIC);
    OneDark           "one-dark"            "One Dark"            true  ONE_DARK,            Some(ATOM);
    Dracula           "dracula"             "Dracula"             true  DRACULA,             Some(Syntax { number: Token::VIOLET, ..VIVID });
    Monokai           "monokai"             "Monokai"             true  MONOKAI,             Some(Syntax { number: Token::VIOLET, ..VIVID });
    Nord              "nord"                "Nord"                true  NORD,                Some(Syntax { keyword: Token::BLUE, function: Token::CYAN, number: Token::VIOLET, ..CLASSIC });
    GruvboxDark       "gruvbox-dark"        "Gruvbox Dark"        true  GRUVBOX_DARK,        Some(Syntax { keyword: Token::RED, function: Token::GREEN, number: Token::VIOLET, ..CLASSIC });
    SolarizedDark     "solarized-dark"      "Solarized Dark"      true  SOLARIZED_DARK,      Some(SOLARIZED);
    GitHubLight       "github-light"        "GitHub Light"        false GITHUB_LIGHT,        Some(GITHUB);
    SolarizedLight    "solarized-light"     "Solarized Light"     false SOLARIZED_LIGHT,     Some(SOLARIZED);
}

impl ThemeId {
    pub fn from_key(key: &str) -> Option<ThemeId> {
        ThemeId::ALL.iter().copied().find(|t| t.key() == key)
    }

    /// Every theme's name in settings.json, for a message about one that isn't known.
    pub fn keys() -> String {
        ThemeId::ALL.iter().map(|t| t.key()).collect::<Vec<_>>().join(", ")
    }
}

impl Serialize for ThemeId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for ThemeId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = String::deserialize(d)?;
        ThemeId::from_key(&key).ok_or_else(|| D::Error::custom(format!("unknown theme \"{key}\". Known themes: {}", ThemeId::keys())))
    }
}

/// The colours the editor draws code in, as tokens, so a colour changed in settings.json changes the code too.
pub struct Syntax {
    pub comment: Token,
    pub keyword: Token,
    pub string: Token,
    pub number: Token,
    pub function: Token,
    pub types: Token,
    pub property: Token,
    pub operator: Token,
    pub tag: Token,
    pub attribute: Token,
}

const CLASSIC: Syntax = Syntax {
    comment: Token::GRAY,
    keyword: Token::VIOLET,
    string: Token::GREEN,
    number: Token::ORANGE,
    function: Token::BLUE,
    types: Token::YELLOW,
    property: Token::TEXT_SOFT,
    operator: Token::TEXT_SOFT,
    tag: Token::BLUE,
    attribute: Token::CYAN,
};
const ATOM: Syntax = Syntax { property: Token::RED, operator: Token::CYAN, tag: Token::RED, attribute: Token::ORANGE, ..CLASSIC };
const VIVID: Syntax = Syntax {
    keyword: Token::PINK,
    string: Token::YELLOW,
    function: Token::GREEN,
    types: Token::CYAN,
    operator: Token::PINK,
    tag: Token::PINK,
    attribute: Token::GREEN,
    ..CLASSIC
};
const SOLARIZED: Syntax = Syntax { keyword: Token::GREEN, string: Token::CYAN, number: Token::PINK, ..CLASSIC };
const GITHUB: Syntax = Syntax {
    keyword: Token::RED,
    string: Token::CYAN,
    number: Token::BLUE,
    function: Token::VIOLET,
    types: Token::ORANGE,
    operator: Token::RED,
    tag: Token::GREEN,
    attribute: Token::BLUE,
    ..CLASSIC
};

/// A theme's colours by what they are for, in token order. The sizes are checked as it compiles.
struct Colors {
    /// Background, sidebar, selected, hover, surface.
    surfaces: [u32; 5],
    /// Border, strong border, border under the pointer.
    lines: [u32; 3],
    /// Text, soft, strong, muted, faint.
    text: [u32; 5],
    /// Accent, under the pointer, pressed, text on it.
    accent: [u32; 4],
    /// Selection, search match, overlay.
    marks: [u32; 3],
    /// The editor's active line, line numbers, the active line's number.
    editor: [u32; 3],
    /// Red, orange, yellow, green, cyan, blue, violet, pink, gray.
    hues: [u32; 9],
    /// The terminal's black, red, green, yellow, blue, magenta, cyan and white.
    ansi: [u32; 8],
    /// The same eight, bright.
    bright: [u32; 8],
}

const fn palette(c: Colors) -> Palette {
    let parts: [&[u32]; 9] = [&c.surfaces, &c.lines, &c.text, &c.accent, &c.marks, &c.editor, &c.hues, &c.ansi, &c.bright];
    let mut out = [0; COUNT];
    let (mut at, mut part) = (0, 0);
    while part < parts.len() {
        let mut i = 0;
        while i < parts[part].len() {
            out[at] = parts[part][i];
            at += 1;
            i += 1;
        }
        part += 1;
    }
    assert!(at == COUNT);
    out
}

const MIDNIGHT: Palette = palette(Colors {
    surfaces: [0x000000, 0x050608, 0x1a1d24, 0x101218, 0x0b0d11],
    lines: [0x1c2028, 0x2e3440, 0x454d5e],
    text: [0xd4d8e0, 0xbcc2cd, 0xffffff, 0x8a93a4, 0x646d7e],
    accent: [0xe9a84c, 0xf0b562, 0xd9983c, 0x1d1505],
    marks: [0x2c4a70, 0x5a4a26, 0xffffff],
    editor: [0x0c0e13, 0x464e5e, 0x9aa3b5],
    hues: [0xf07f70, 0xf09a5a, 0xe9c46a, 0x8ccf7a, 0x66cccc, 0x7cb4f0, 0xc792ea, 0xf08fb8, 0x8a93a4],
    ansi: [0x2a303c, 0xf07f70, 0x8ccf7a, 0xe9c46a, 0x7cb4f0, 0xc792ea, 0x66cccc, 0xc8cfdb],
    bright: [0x687286, 0xff9f92, 0xa8e098, 0xf5d98e, 0xa0caf8, 0xdab2f5, 0x90e0e0, 0xffffff],
});

const HIGH_CONTRAST_DARK: Palette = palette(Colors {
    surfaces: [0x000000, 0x000000, 0x2b2b2b, 0x1c1c1c, 0x000000],
    lines: [0x8c8c8c, 0xb4b4b4, 0xffffff],
    text: [0xffffff, 0xf2f2f2, 0xffffff, 0xd6d6d6, 0xb8b8b8],
    accent: [0xffc04d, 0xffd07a, 0xffb326, 0x000000],
    // Any brighter and the editor couldn't show them as they are: it draws both partly see-through (theme.rs).
    marks: [0x00507f, 0x5c3c24, 0xffffff],
    editor: [0x1c1c1c, 0xb8b8b8, 0xffffff],
    hues: [0xff8f85, 0xffa860, 0xffe066, 0x7ff07f, 0x66f0f0, 0x8cc4ff, 0xdba6ff, 0xff9fd0, 0xc0c0c0],
    ansi: [0x4a4a4a, 0xff8f85, 0x7ff07f, 0xffe066, 0x8cc4ff, 0xdba6ff, 0x66f0f0, 0xe6e6e6],
    bright: [0xa8a8a8, 0xffb3ac, 0xaaffaa, 0xfff0a0, 0xb8daff, 0xebccff, 0xa6ffff, 0xffffff],
});

const HIGH_CONTRAST_LIGHT: Palette = palette(Colors {
    surfaces: [0xffffff, 0xffffff, 0xdcdcdc, 0xebebeb, 0xffffff],
    lines: [0x6e6e6e, 0x4a4a4a, 0x000000],
    text: [0x000000, 0x141414, 0x000000, 0x303030, 0x484848],
    accent: [0x7a3e00, 0x8f4a00, 0x632f00, 0xffffff],
    marks: [0xa8cdff, 0xffd75e, 0x000000],
    editor: [0xebebeb, 0x484848, 0x000000],
    hues: [0x9c0f0f, 0x8a3a00, 0x664b00, 0x0b5a0b, 0x00565c, 0x003f9e, 0x5f1a9c, 0x930a56, 0x464646],
    ansi: [0x000000, 0x9c0f0f, 0x0b5a0b, 0x664b00, 0x003f9e, 0x5f1a9c, 0x00565c, 0x4d4d4d],
    bright: [0x3d3d3d, 0xb01414, 0x0e660e, 0x705300, 0x0a4cb5, 0x6f25b0, 0x006068, 0x595959],
});

const ONE_DARK: Palette = palette(Colors {
    surfaces: [0x282c34, 0x21252b, 0x3a404b, 0x2c313a, 0x2c313a],
    lines: [0x3b414d, 0x4b5263, 0x636d83],
    text: [0xc3c8d2, 0xabb2bf, 0xeceff4, 0x9097a5, 0x727a89],
    accent: [0x61afef, 0x7abdf3, 0x4fa0e2, 0x10202e],
    marks: [0x44567a, 0x5c4d2a, 0xffffff],
    editor: [0x2c313c, 0x5a6274, 0xabb2bf],
    hues: [0xe06c75, 0xd19a66, 0xe5c07b, 0x98c379, 0x56b6c2, 0x61afef, 0xc678dd, 0xe88bb0, 0x7f8694],
    ansi: [0x3f4451, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf],
    bright: [0x7a8291, 0xef8a92, 0xb1d696, 0xf0d197, 0x85c4f6, 0xd699e8, 0x7bcad4, 0xeceff4],
});

const DRACULA: Palette = palette(Colors {
    surfaces: [0x282a36, 0x21222c, 0x44475a, 0x343746, 0x2f3140],
    lines: [0x3c3f51, 0x545872, 0x6f7496],
    text: [0xf8f8f2, 0xdcdde0, 0xffffff, 0xa9adc6, 0x7f86ab],
    accent: [0xbd93f9, 0xcaa8fa, 0xae80f2, 0x21162f],
    marks: [0x4f5475, 0x6a5a2c, 0xffffff],
    editor: [0x30323f, 0x6272a4, 0xf8f8f2],
    hues: [0xff6e6e, 0xffb86c, 0xf1fa8c, 0x50fa7b, 0x8be9fd, 0x8fb0f5, 0xbd93f9, 0xff79c6, 0x7b8ab8],
    ansi: [0x44475a, 0xff5f5f, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2],
    bright: [0x7b8ab8, 0xff8080, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff],
});

const MONOKAI: Palette = palette(Colors {
    surfaces: [0x272822, 0x1e1f1c, 0x414339, 0x31322b, 0x2d2e27],
    lines: [0x3b3c33, 0x53554a, 0x75715e],
    text: [0xf8f8f2, 0xdcdcd2, 0xffffff, 0xaaa996, 0x858370],
    accent: [0xe6db74, 0xeee591, 0xd6cb62, 0x23210c],
    marks: [0x55574a, 0x6a5a1e, 0xffffff],
    editor: [0x31322b, 0x6f7064, 0xc2c2bf],
    hues: [0xff6b6b, 0xfd971f, 0xe6db74, 0xa6e22e, 0x66d9ef, 0x7cb7ff, 0xae81ff, 0xff5c94, 0x8f8b76],
    ansi: [0x45463c, 0xff5c94, 0xa6e22e, 0xe6db74, 0x66b7ef, 0xae81ff, 0x66d9ef, 0xe8e8e0],
    bright: [0x8f8b76, 0xff85b0, 0xc0f25c, 0xf2ea9c, 0x92cdf7, 0xc6a5ff, 0x98e7f6, 0xffffff],
});

const NORD: Palette = palette(Colors {
    surfaces: [0x2e3440, 0x292e39, 0x434c5e, 0x3b4252, 0x353c4a],
    lines: [0x3f4758, 0x4c566a, 0x66728a],
    text: [0xd8dee9, 0xc7cedb, 0xeceff4, 0xa2acbf, 0x7f8ba1],
    accent: [0x88c0d0, 0x9ccdda, 0x78b2c3, 0x1c2a30],
    marks: [0x4a6285, 0x665a3a, 0xffffff],
    editor: [0x353c4a, 0x66728a, 0xd8dee9],
    hues: [0xd9818a, 0xd99a82, 0xebcb8b, 0xa3be8c, 0x88c0d0, 0x8cacce, 0xc09bba, 0xdb9fbe, 0x8c98af],
    ansi: [0x4c566a, 0xd9818a, 0xa3be8c, 0xebcb8b, 0x8cacce, 0xc09bba, 0x88c0d0, 0xe5e9f0],
    bright: [0x8c98af, 0xe79da5, 0xb9d2a4, 0xf3dba8, 0xa8c3df, 0xd3b4ce, 0x9fd3cf, 0xffffff],
});

const GRUVBOX_DARK: Palette = palette(Colors {
    surfaces: [0x282828, 0x1d2021, 0x45403d, 0x32302f, 0x302e2d],
    lines: [0x3c3836, 0x504945, 0x7c6f64],
    text: [0xebdbb2, 0xd5c4a1, 0xfbf1c7, 0xa89984, 0x8a7d70],
    accent: [0xfe8019, 0xfe9540, 0xec7410, 0x241303],
    marks: [0x4f5f5c, 0x6b5518, 0xffffff],
    editor: [0x32302f, 0x7c6f64, 0xd5c4a1],
    hues: [0xfb5d4c, 0xfe8019, 0xfabd2f, 0xb8bb26, 0x8ec07c, 0x83a598, 0xd3869b, 0xe89ab0, 0x928374],
    ansi: [0x504945, 0xfb5d4c, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xd5c4a1],
    bright: [0x928374, 0xff8375, 0xd0d34a, 0xffd262, 0xa3c2b6, 0xe5a5b6, 0xabd69c, 0xfbf1c7],
});

// Solarized's own bright colours are its greys, which many programs' bright text would disappear into. These are
// its colours, lighter (or darker on the light background).
const SOLARIZED_DARK: Palette = palette(Colors {
    surfaces: [0x002b36, 0x00242e, 0x0d4250, 0x073642, 0x073642],
    lines: [0x0f4452, 0x23596a, 0x41727f],
    text: [0xa3b1b1, 0x93a1a1, 0xeee8d5, 0x839496, 0x657b83],
    accent: [0xd0a01a, 0xdcb03a, 0xbd9010, 0x00212b],
    marks: [0x1c5a6c, 0x54500f, 0xffffff],
    editor: [0x073642, 0x4f6d76, 0x93a1a1],
    hues: [0xec5f5c, 0xe0703a, 0xc99a12, 0x94a614, 0x35ada4, 0x3f9be0, 0x8a8fdc, 0xe0609c, 0x6f858c],
    ansi: [0x1a4c5a, 0xec5f5c, 0x94a614, 0xc99a12, 0x3f9be0, 0xe0609c, 0x35ada4, 0xb5bfb8],
    bright: [0x6f858c, 0xf58683, 0xb0c234, 0xdfb63c, 0x6cb6ee, 0xec88b5, 0x5fc9c0, 0xfdf6e3],
});

const SOLARIZED_LIGHT: Palette = palette(Colors {
    surfaces: [0xfdf6e3, 0xf3ecd9, 0xe3dcc6, 0xebe4d0, 0xfefaee],
    lines: [0xded7c2, 0xc6c0ad, 0xa7a697],
    text: [0x4c626a, 0x586e75, 0x073642, 0x5d7279, 0x7f8e93],
    accent: [0x946c00, 0xa57a05, 0x805d00, 0xffffff],
    marks: [0xc5d9dc, 0xf3dc8c, 0x000000],
    editor: [0xf3ecd9, 0xa0aaa6, 0x586e75],
    hues: [0xcf2e2b, 0xbd4713, 0x8f6900, 0x667300, 0x1d7d76, 0x1f75b5, 0x5b60b8, 0xc2307a, 0x74868b],
    ansi: [0x073642, 0xcf2e2b, 0x667300, 0x8f6900, 0x1f75b5, 0xc2307a, 0x1d7d76, 0x74868b],
    bright: [0x586e75, 0xb82421, 0x576200, 0x7a5900, 0x1764a0, 0xaa2468, 0x146a64, 0x657b83],
});

const GITHUB_LIGHT: Palette = palette(Colors {
    surfaces: [0xffffff, 0xf6f8fa, 0xdfe4ea, 0xeaeef2, 0xffffff],
    lines: [0xd8dee4, 0xc4ccd4, 0x9da7b1],
    text: [0x1f2328, 0x32383f, 0x0a0c10, 0x59636e, 0x818b98],
    accent: [0x0969da, 0x2a7de1, 0x0757b8, 0xffffff],
    marks: [0xb6d7ff, 0xffe58a, 0x000000],
    editor: [0xf6f8fa, 0x9aa3ad, 0x1f2328],
    hues: [0xcf222e, 0xa84300, 0x8a6100, 0x1a7f37, 0x0a3069, 0x0969da, 0x8250df, 0xbf3989, 0x6e7781],
    ansi: [0x24292f, 0xcf222e, 0x1a7f37, 0x8a6100, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781],
    bright: [0x57606a, 0xa40e26, 0x116329, 0x744f00, 0x0757b8, 0x6b3fc4, 0x136a70, 0x7f8993],
});

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of two colours, 1 (none) to 21 (black on white).
    fn contrast(a: u32, b: u32) -> f64 {
        let luminance = |v: u32| {
            let ch = |shift: u32| {
                let s = ((v >> shift) & 0xff) as f64 / 255.;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn at_least(theme: ThemeId, tokens: &[Token], on: Token, min: f64) {
        let p = theme.palette();
        for t in tokens {
            let got = contrast(p[*t as usize], p[on as usize]);
            assert!(got >= min, "{}: {t:?} on {on:?} is {got:.2}, under {min}", theme.name());
        }
    }

    const HUES: [Token; 9] = [Token::RED, Token::ORANGE, Token::YELLOW, Token::GREEN, Token::CYAN, Token::BLUE, Token::VIOLET, Token::PINK, Token::GRAY];

    #[test]
    fn keys_are_unique_and_read_back() {
        for (i, t) in ThemeId::ALL.iter().enumerate() {
            assert_eq!(ThemeId::from_key(t.key()), Some(*t), "two themes are called {}", t.key());
            assert_eq!(*t as usize, i);
        }
        assert_eq!(ThemeId::from_key("system"), None, "\"system\" follows macOS");
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for &t in ThemeId::ALL {
            for on in [Token::BG, Token::RAIL] {
                at_least(t, &[Token::TEXT, Token::TEXT_SOFT, Token::TEXT_STRONG], on, 4.5);
                at_least(t, &[Token::MUTED], on, 4.);
                at_least(t, &[Token::FAINT], on, 2.7);
            }
            at_least(t, &[Token::TEXT], Token::RAISED, 4.5);
            at_least(t, &[Token::TEXT], Token::SELECTION, 3.);
            at_least(t, &[Token::ON_AMBER], Token::AMBER, 3.9);
            at_least(t, &HUES, Token::BG, 3.);
            let bg = t.palette()[Token::BG as usize];
            assert_eq!(t.is_dark(), contrast(bg, 0xffffff) > contrast(bg, 0x000000), "{}", t.name());
        }
    }

    #[test]
    fn high_contrast_themes_are() {
        for t in [ThemeId::HighContrastDark, ThemeId::HighContrastLight] {
            at_least(t, &[Token::TEXT, Token::TEXT_SOFT, Token::TEXT_STRONG, Token::MUTED, Token::FAINT, Token::AMBER, Token::LINE_NUMBER], Token::BG, 7.);
            at_least(t, &HUES, Token::BG, 7.);
            at_least(t, &[Token::TEXT, Token::MUTED], Token::RAISED, 7.);
            at_least(t, &[Token::TEXT], Token::SELECTION, 7.);
            at_least(t, &[Token::TEXT], Token::MATCH, 7.);
            at_least(t, &[Token::LINE, Token::LINE_STRONG], Token::BG, 4.5);
            let p = t.palette();
            // The terminal's black is left out: in the dark theme it is there to be a background.
            for i in Token::ANSI_RED as usize..COUNT {
                let got = contrast(p[i], p[Token::BG as usize]);
                assert!(got >= 7., "{}: {} is {got:.2}", t.name(), theme::NAMES[i]);
            }
        }
    }
}
