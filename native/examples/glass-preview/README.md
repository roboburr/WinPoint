# WinPoint Glass Preview

Een zelfstandig voorbeeldvenster met `rust-glass` op GNOME Wayland. De schuifregelaar past de glaskleur aan, de schakelaar vermindert de transparantie en de herstelknop zet beide instellingen terug. Het glas gebruikt de lokaal gegenereerde achtergrond binnen het venster.

## Openen

Voer vanuit de WinPoint-repository uit. De eerste build haalt de vastgelegde Cargo-afhankelijkheden op. Voor het renderen is een werkende Vulkan-driver nodig.

```sh
cargo run --locked --manifest-path native/examples/glass-preview/Cargo.toml
```

Het voorbeeld heeft een eigen Cargo-workspace en hoort bij de optionele ontwikkelvoorbeelden. `rust-glass` is beschikbaar onder MIT of Apache-2.0.

## Verifiëren

Start in een GNOME Wayland-sessie met `DISPLAY` uitgeschakeld. Bij een native Wayland-handle vermeldt het venster dit in de terminal. `WAYLAND_DEBUG=client` toont de buffercommit en de bijbehorende framecallback. `RUST_GLASS_TRACE` kan de gerenderde frames naar een bestand schrijven.

```sh
env -u DISPLAY RUST_GLASS_TRACE=/tmp/winpoint-glass-frames.log \
  cargo run --locked --manifest-path native/examples/glass-preview/Cargo.toml

cargo test --locked --manifest-path native/examples/glass-preview/Cargo.toml \
  -- --ignored --nocapture
```

De GPU-test bedient de drie knoppen en regelaars en vergelijkt de gerenderde pixels. Een echte vensterstart is afzonderlijk geverifieerd op GNOME Shell 51 via Wayland. De GPU-test draaide op een NVIDIA GeForce RTX 3080 via Vulkan.
