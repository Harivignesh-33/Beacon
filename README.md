# Beacon

A fast, lightweight Spotlight-style launcher for Linux (GTK3), written in Rust.

## Layout
- `core/` — matcher, calculator (Pratt parser), mmap'd file index, history
- `app/` — GTK3 UI (gtk-rs), binary `beacon2`

## Build & install
```sh
sudo apt install libgtk-3-dev
./install.sh
beacon2 --show
```

## License
MIT — see [LICENSE](LICENSE).
