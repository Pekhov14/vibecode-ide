# Vibus editor

Experimental personal project / Work in progress — exploring native GPU-rendered UI in Rust.

![VibeCode](VibeCode.webp)


## Features

- Native GUI powered by GPU rendering — no Electron runtime
- Syntax highlighting for Rust, TOML, and Markdown via tree-sitter grammars
- File explorer with expandable directories
- Multiple tabs with keyboard switching
- Built-in diff with unified and split layouts
- Settings for theme, font size, line numbers, word wrap, and code folding
- Dark and light themes

## Keyboard shortcuts

| Action              | macOS                         | Windows / Linux               |
|---------------------|-------------------------------|-------------------------------|
| Save                | `⌘ S`                         | `Ctrl S`                      |
| Save as…            | `⌘ ⇧ S`                       | `Ctrl Shift S`                |
| Open file           | `⌘ O`                         | `Ctrl O`                      |
| New file            | `⌘ N`                         | `Ctrl N`                      |
| Close tab           | `⌘ W`                         | `Ctrl W`                      |
| Next / previous tab | `Ctrl Tab` / `Ctrl Shift Tab` | `Ctrl Tab` / `Ctrl Shift Tab` |
| Settings            | `⌘ ,`                         | `Ctrl ,`                      |
| Toggle side dock    | `⌘ B`                         | `Ctrl B`                      |
| Toggle bottom dock  | `⌘ J`                         | `Ctrl J`                      |

## Tech stack

- Rust (edition 2024)
- `gpui-kit` 0.9 with `tree-sitter-rust`, `tree-sitter-toml`, and `tree-sitter-markdown`
- Native GPU-rendered UI

## License

MIT — see [LICENSE](LICENSE). Copyright (c) 2026 Pekhov14.
