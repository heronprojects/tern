# Tern themes

> **Be careful.** A theme file comes from another person. Tern refuses every way a theme could
> run code, load something from the internet or send a request (see "Safety rules" below), but a
> theme can still hide parts of the interface, change text or colours, or mislead you with a fake
> lock icon or a fake address bar. Only the official Tern browser from
> [heronprojects/tern](https://github.com/heronprojects/tern) is safe as a program. Read a theme
> before you use it, and only use themes from people you trust.

## What a theme can do

A Tern theme is one JSON file. It can:

- replace the colours (CSS variables) of the Tern window (tabs, toolbar, address bar, dropdown,
  find bar, assistant panel, status bar, toasts, drag veil), and
- add your own CSS to the window and to Tern's built-in pages (`tern://start`, `tern://settings`,
  `tern://history`, `tern://bookmarks`, `tern://passwords`, `tern://update`, `tern://memory`,
  `tern://downloads`, `tern://shortcuts`, `tern://privacy`, `tern://tutorial`).

A theme is **visual only**. It applies to normal Tern. It does not apply to Silent Tern, and it
never changes websites you visit.

## Safety rules

Tern checks every theme before it uses it. A theme file with any of the following is refused
(and Settings -> Themes shows why):

- No `<` (so no HTML tags or `</style>`), no `\` (so no CSS escapes that could hide a keyword).
- No `url(...)`, `src(...)`, `image-set(...)`, `-webkit-image-set(...)`, `image(...)`,
  `cross-fade(...)`, `element(...)`.
- No `@import`, `@font-face`, `@namespace`, `@document`.
- No `http:`, `https:`, `ftp:`, `file:`, `data:`, `javascript:`, `vbscript:`, or `//`.
- No `expression(...)`, `behavior:`, `-moz-binding`.
- Colour values may only use letters, digits, `#`, `(`, `)`, `,`, `.`, `%`, `-`, `_` and spaces,
  and may not contain `url()`, `src()`, `image()`, `image-set()`, `cross-fade()`, `element()` or
  `expression()`. Colour names may only use letters, digits, `-` and `_` after `--`.
- CSS comments (`/* ... */`) are removed before the check, so they cannot hide anything.
- At most 200 colours and 100,000 bytes of CSS.

This means a theme cannot load images, fonts, stylesheets or anything else over the network, and
it cannot run scripts. A theme is just colours and CSS.

## Where themes live

Put your theme files in the `themes` folder of Tern's data folder:

```
%APPDATA%\Tern\themes\
```

A folder from before the rename (`%APPDATA%\rqute`) is moved to `%APPDATA%\Tern` on the first start, so your data and themes come with it.

The folder is created for you. The file name without `.json` is the theme's **id**. For example
`aurora.json` has the id `aurora`.

Use Settings -> Themes to choose one:

1. Open **Settings** (`tern://settings`).
2. Scroll to **Themes** (or click **Themes** in the left sidebar).
3. Put your `.json` file in the themes folder, then press **Refresh** if Tern was already open.
4. Pick the theme in the **Custom theme** dropdown. It applies at once.
5. Pick **None** to go back to the normal theme from Appearance.

Settings -> Themes also has **Open folder** and shows the folder path, how many themes were
found, and the reasons for any files that were refused.

The choice is saved in your profile's `settings.json` as `custom_theme`.

## Theme file format

All fields are optional except that a theme without any content does nothing.

```json
{
  "name": "Aurora",
  "dark": true,
  "colors": {
    "--accent": "#5eead4",
    "--frame": "#0d1117",
    "--toolbar": "#161b22",
    "--tab-hover": "#21262d",
    "--text": "#e6edf3",
    "--muted": "#9da7b3",
    "--line": "#30363d",
    "--sep": "#30363d",
    "--field": "#0d1117",
    "--field-border": "#3b4654",
    "--bg": "#0d1117",
    "--surface": "#161b22",
    "--surface-2": "#1b222c",
    "--line-soft": "#252c36"
  },
  "chrome_css": "#tabbar { box-shadow: inset 0 -2px 0 var(--accent); }",
  "page_css": ".card { border-radius: 2px; } .head h1 { letter-spacing: 0.5px; }"
}
```

| Field | Type | What it does |
| --- | --- | --- |
| `name` | text | Name shown in the Settings dropdown. If empty, the file name is used. At most 60 characters. |
| `dark` | `true` / `false` | Base look while the theme is active. `true` uses the dark base and tells websites you prefer dark (`prefers-color-scheme`); `false` uses the light base. Default: `true`. |
| `colors` | object | CSS variable name -> colour value. Applied to the window **and** to built-in pages. Names start with `--`. |
| `chrome_css` | text | Extra CSS for the Tern window (tabs, toolbar, dropdown, assistant panel, status bar, ...). |
| `page_css` | text | Extra CSS for Tern's built-in pages (start, settings, history, bookmarks, ...). |

`colors` is applied first, then `chrome_css` / `page_css`, so CSS rules can override colours and
change layout, borders, shadows, fonts, spacing and so on.

## Colour variables

Shared names (set them in `colors` once, and both the window and built-in pages get them):

| Variable | Dark default | Light default | Used for |
| --- | --- | --- | --- |
| `--text` | `#ebebeb` | `#1b1b1b` | Main text |
| `--muted` | `#a3a3a3` | `#5c5c5c` | Secondary text, labels |
| `--faint` | `#6e6e6e` | `#8f8f8f` | Hints, counts, disabled icons |
| `--accent` | `#4c9bff` | `#0b63d6` | The one accent colour: focus rings, selected row, buttons, spinner, toasts |
| `--accent-soft` | `rgba(76, 155, 255, 0.20)` (window) | `rgba(11, 99, 214, 0.13)` (window) | Soft accent background (selected suggestion, assistant message, active nav item) |
| `--accent-text` | `#ffffff` | `#ffffff` | Text on accent backgrounds |
| `--line` | window `#111111`, pages `#3a3a3a` | window `#b9b9b9`, pages `#d2d2d2` | Borders and dividers |
| `--field` | `#1a1a1a` | `#ffffff` | Address/find/search input background |
| `--field-border` | `#3e3e3e` | `#c2c2c2` | Input border |
| `--hover` | window `rgba(255, 255, 255, 0.07)`, pages `rgba(255, 255, 255, 0.06)` | window `rgba(0, 0, 0, 0.06)`, pages `rgba(0, 0, 0, 0.045)` | Hover background |
| `--warn` | `#e8a03c` | `#a35f00` | Warnings, "not secure", muted tab icon, "No matches" |

Window only (chrome.html):

| Variable | Dark default | Light default | Used for |
| --- | --- | --- | --- |
| `--frame` | `#1c1c1c` | `#dfdfdf` | Tab strip background, status bar background |
| `--toolbar` | `#2a2a2a` | `#f8f8f8` | Active tab, toolbar, find bar, page area background |
| `--popup` | `#262626` | `#ffffff` | Suggestion dropdown, question bar, assistant panel |
| `--sep` | `#3a3a3a` | `#c4c4c4` | Thin separators between tabs, toolbar groups and status cells |
| `--pressed` | `rgba(255, 255, 255, 0.12)` | `rgba(0, 0, 0, 0.10)` | Pressed button / active toolbar button |
| `--tab-hover` | `#252525` | `#ebebeb` | Hovered inactive tab |
| `--star` | `#f2c14e` | `#c88a00` | Bookmarked star |
| `--close` | `#c42b1c` | `#c42b1c` | Close window button on hover |
| `--veil` | `#242424` | `#e6e6e6` | Colour the window fades to while dragged (the page veil follows it automatically) |

Built-in pages only (pages.rs):

| Variable | Dark default | Light default | Used for |
| --- | --- | --- | --- |
| `--bg` | `#1f1f1f` | `#f8f8f8` | Page background |
| `--surface` | `#2a2a2a` | `#ffffff` | Cards, lists, tables, buttons |
| `--surface-2` | `#252525` | `#f1f1f1` | Settings sidebar, save bar, secondary background |
| `--line-soft` | `#303030` | `#e4e4e4` | Row dividers inside cards and lists |
| `--link` | `#8bbcff` | `#0b57c2` | Links and links-like highlights |
| `--danger` | `#ff7b6e` | `#c42b1c` | Delete / clear buttons and errors |
| `--ok` | `#6cc884` | `#1e7d36` | Success text |

Layout variables set by Rust (window only): `--tab-h` (tab strip height, default `34px`),
`--nav-h` (`40px`), `--find-h` (`36px`), `--status-h` (`22px`), `--assistant-w` (assistant panel
width), `--bars` (open bars above the page), `--ui-scale`, `--font`, `--addr-left`. Tern sets
these as inline styles on every update, so to change them use `chrome_css` with `!important`,
for example:

```json
"chrome_css": ":root { --tab-h: 38px !important; --nav-h: 44px !important; }"
```

## Styling with CSS (`chrome_css` and `page_css`)

Both fields take ordinary CSS (rules, `@media`, `@supports`, `@keyframes`, comments). Keep the
safety rules: no `url()`, no `@import`, no `@font-face`, no `http(s):`, no `<`, no `\`.

### Window selectors (chrome_css)

| Selector | Element |
| --- | --- |
| `html`, `body` | The whole window, font, base colours |
| `#tabbar` | Tab strip (title bar) |
| `#appicon` | Tern icon at the left of the tab strip |
| `#tab-strip`, `.tab` | The tabs |
| `.tab.active` | The selected tab |
| `.tab.pinned` | A pinned tab |
| `.tab-title`, `.tab-fav`, `.tab-close`, `.tab-mute` | Parts of a tab |
| `.tab.suspended` | A tab whose page was unloaded |
| `.spinner` | Loading spinner on a tab |
| `#newtab` | New tab button (`+`) |
| `#drag-space` | Empty draggable area of the title bar |
| `#wincontrols`, `#win-min`, `#win-max`, `#win-close` | Window buttons |
| `#navbar` | Toolbar row |
| `.navbtn` | Toolbar buttons (back, forward, reload, home, find, assistant, silent, bookmarks, history, downloads, settings, menu) |
| `.nav-sep` | Vertical separator in the toolbar |
| `#addr` | Address field container |
| `#addr-id` | Lock / info / globe / site symbol left of the address |
| `#address` | The address input itself |
| `#addr-pass`, `#addr-star` | Password and bookmark buttons in the address field |
| `#drawer` | Suggestion dropdown |
| `.row`, `.row.selected`, `.row-label`, `.row-detail`, `.row-tag`, `mark` | A suggestion row and its parts |
| `#findbar`, `#find-field`, `#find-input`, `#find-status`, `.findbtn` | Find bar |
| `#askbar` | Question bar (permissions, pop-ups, downloads without a folder) |
| `#middle` | Empty area under the bars where the page view sits |
| `#assistant`, `.as-head`, `#as-log`, `.as-msg`, `.as-note`, `.as-btn`, `#as-foot`, `#as-input` | Tern Assistant panel |
| `#statusbar`, `#status-url`, `.cell` | Status bar and its cells |
| `#toast` | Notification toast |
| `#veil` | Drag veil with the Tern icon |

Useful ids in the status bar: `#status-tor`, `#status-loading`, `#status-pin`, `#status-zoom`,
`#status-tabs`, `#status-profile`.

### Built-in page selectors (page_css)

All built-in pages share one stylesheet (`BASE_CSS` in `src/pages.rs`):

| Selector | Element |
| --- | --- |
| `.page` | The content column of list pages (history, bookmarks, passwords, update, memory, downloads, shortcuts, privacy) |
| `.head`, `.head h1`, `.head .count`, `.filter` | Page header and search filter |
| `.group` | Section heading inside a page |
| `.card` | Card box in settings and tutorial |
| `.set`, `.set .txt`, `.set .ctl` | One settings row |
| `.btn`, `.btn.primary`, `.btn.danger` | Buttons |
| `.list`, `.item`, `.item .title`, `.item .host`, `.item .time`, `.item .fav` | Lists (history, bookmarks, passwords) |
| `input[type="text"]`, `input[type="search"]`, `input[type="number"]`, `select` | Form fields |
| `kbd`, `code` | Keyboard keys and inline code |
| `.empty` | Empty-state message |
| `.dlg`, `.dlg form`, `.dlg-field`, `.dlg-foot`, `.dlg-err` | Dialogs (shared `ui/dialog.js`) |
| `.side`, `.side button.nav`, `.side .title`, `.side .path` | Settings / Silent Tern settings / tutorial sidebar |
| `main`, `.inner`, `section h2`, `section h3` | Settings main column |
| `.savebar`, `.savebar .msg` | Settings save bar |
| `.keys`, `.keys td`, `.keys th`, `.keys input` | Keyboard shortcut table |
| `.tiles`, `.tile`, `.tile.add`, `.search`, `.brand`, `.foot` | Start page |
| `.layout` | Settings page layout |
| `.tut`, `.tut-find`, `.tut code` | Tutorial page |
| `.mem`, `.mem-sum`, `.mem-note` | Memory page |
| `.up-card`, `.up-notes`, `.up-bar`, `.up-btn` | Update page |
| `.dl`, `.dl .info`, `.dl .bar`, `.dl .do` | Downloads page |
| `.sc`, `.folder`, `.grid`, `.hint` | Shortcuts page |
| `.tiles3`, `.two`, `.opts`, `.bar2` | Privacy page |
| `.pw-card`, `.pw-row`, `.pw-actions`, `.pw-btn`, `.pw-msg` | Passwords page |

Example: compact, square tabs with a coloured top line and a different font:

```json
{
  "chrome_css": ":root { --tab-h: 32px !important; } .tab { border-radius: 0; } .tab.active { box-shadow: inset 0 3px 0 var(--accent), inset 1px 0 0 var(--line), inset -1px 0 0 var(--line); } #address { font-family: 'Consolas', monospace; }"
}
```

## Limits and troubleshooting

- The theme is loaded when you select it and when you press **Refresh**. Editing a file in the
  themes folder does not change the window until you select it again (or press Refresh and pick
  it again).
- A theme that is not listed had a problem. Settings -> Themes shows the reasons, for example:
  `aurora.json: CSS may not contain url()` or `aurora.json: not valid JSON: ...`.
- Themes work in normal Tern only. Silent Tern always stays black and white.
- `dark` controls the base palette, `color-scheme` and what websites see for
  `prefers-color-scheme` while the theme is active. The System/Light/Dark choice in Appearance is
  used again when you pick **None**.
- A theme cannot use images, web fonts or any network address. Use colours, gradients, borders,
  shadows, and system fonts (for example `Segoe UI`, `Consolas`, `Cascadia Mono`).
- Themes are shared by all profiles of this Windows user, because they live in the `themes`
  folder next to the profiles. The selected theme is saved per profile.

## Prompt for an AI coding agent

Copy this block, paste it into your coding AI agent, and replace the last line with the theme you want. The agent reads `THEMES.md` from the link in the prompt:

```text
You are making a custom theme for the Tern browser. First read the full theme guide at https://raw.githubusercontent.com/heronprojects/tern/main/THEMES.md (if that does not load, try https://github.com/heronprojects/tern/blob/main/THEMES.md) and follow it exactly.

Return one valid JSON file for Tern, with this shape:
{
  "name": "...",
  "dark": true or false,
  "colors": { "--variable": "value", ... },
  "chrome_css": "optional CSS for the Tern window",
  "page_css": "optional CSS for Tern's built-in pages"
}

Hard rules:
- Use only colour variables listed in THEMES.md (chrome, built-in pages, and shared ones). Names must start with -- and use only letters, digits, - and _.
- Colour values may only use letters, digits, # ( ) , . % - _ and spaces. Do not use !important, quotes, ; or slashes in colour values.
- chrome_css and page_css may contain normal CSS rules, @media, @supports and @keyframes. They MUST NOT contain any of: < > \\ url( image-set( image( cross-fade( element( @import @font-face @namespace @document http: https: ftp: file: data: javascript: vbscript: // expression( behavior: -moz-binding. Never use backslashes. No HTML, no scripts, no images, no web fonts.
- Use only selector names documented in THEMES.md. To change layout variables like --tab-h or --nav-h use !important in chrome_css.
- Keep the result usable: readable contrast, visible focus/accent colour, nothing important hidden unless asked.
- Set "dark" correctly for the palette you chose.

Before answering, check your JSON against the rules above. Reply with the JSON file only, in one code block, and tell me the file name to save it as (%APPDATA%\\Tern\\themes\\<name>.json) and that I then pick it in Settings -> Themes.

Theme request: <describe the theme you want here: mood, colours, inspiration, light or dark, any layout changes>
```
