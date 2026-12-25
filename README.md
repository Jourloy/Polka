# Polka

**A file explorer for Windows that shows at a glance what takes up space.**

Written in Rust with [GPUI](https://github.com/zed-industries/gpui), drawn on the GPU and built into a single EXE.

![Polka's window: folders with their own colors and icons, each with its size](docs/overview.png)

## Features

- **Folder sizes in the list.** They are counted in parallel and grow as you watch; the heaviest ones are red.
- **Size map.** The folder as tiles: the more space an item takes, the bigger its tile.
- **Hints on what can go.** Folders such as `node_modules` and `target` are labeled "can be rebuilt".
- **Colors and icons.** Give any file or folder its own, and pin the ones you need to the sidebar.
- **Preview with Space.** Photos, video, sound and text, in the formats Windows itself can open.
- **Tabs, a filter and a path field**, all within reach of the keyboard.
- **Drag and drop** between folders, and to and from other programs. Polka stays behind the window you are dragging to.

![The same folder as a size map](docs/map.png)

## Build

You need Windows 10 or 11, [Rust](https://rustup.rs) and Visual Studio Build Tools with the
"Desktop development with C++" workload. Tested on Windows 11 with Rust 1.101.

```powershell
git clone https://github.com/Jourloy/Polka.git
cd Polka
cargo build --release
```

The program is `target\release\polka.exe`. It can take the folder to start in:

```powershell
.\target\release\polka.exe D:\Games
```

## Keys

| Keys | Action |
| --- | --- |
| `Space` | preview |
| `Enter` / `Ctrl Enter` | open / open in a new tab |
| `Backspace`, `Alt ↑` | parent folder |
| `Alt ←` / `Alt →` | back / forward |
| `Ctrl T` / `Ctrl W` / `Ctrl Tab` | new tab / close tab / next tab |
| `Ctrl L` | type a path |
| `Ctrl F` | filter |
| `Ctrl M` | size map |
| `Ctrl H` | hidden files |
| `Ctrl C` / `Ctrl X` / `Ctrl V` | copy / cut / paste |
| `Ctrl Shift C` | copy the path |
| `Ctrl Shift N` | new folder |
| `F2` | rename |
| `Del` / `Shift Del` | move to the Recycle Bin / delete permanently |
| `F5` | refresh and count the sizes again |

## Where colors and icons are kept

Colors, icons and pins are stored in `%APPDATA%\Polka\marks.json`, not in the files themselves.
Set the `POLKA_DATA` environment variable to keep them in another folder.

## Development

```powershell
cargo test
cargo clippy --all-targets
```

## License

Polka is available under the [MIT License](LICENSE). The Geist and Lora fonts are distributed under the SIL Open Font License 1.1; the license texts are in [assets/fonts](assets/fonts).
