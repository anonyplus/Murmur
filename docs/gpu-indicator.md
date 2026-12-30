# Experimental GPU indicator

On a local Windows desktop, run `cargo run --release --locked --features gpu-indicator`. Use **Settings → Appearance** to try Capsule, Mini Bar, Notch and Orb. The default build keeps the layered renderer.

## Rendering

Murmur enumerates adapters in minimum-power order and creates a D3D11 device on the adapter that owns the entire indicator rectangle. Desktop Duplication copies the indicator area into a shader resource on that device. A single pixel shader filters and refracts the backdrop, applies a rim and animates the audio levels. Only the 112-byte constant buffer is mapped for writing. Desktop pixels stay on the GPU.

A premultiplied DirectComposition swap chain limits queued frames to one. The frame-latency handle follows the output refresh rate. DWM timing sets a bounded wait, with DwmFlush as a fallback. The renderer skips backdrop copies outside the reported dirty and move rectangles and skips identical frames. A new location forces a fresh copy. Hiding the indicator releases the duplication session, swap chain and device.

The layered renderer handles text chips, toasts, hover controls, screenshot freezes, Remote Desktop and unsupported outputs. Rotation, a failed capture or a device change can also trigger fallback. After a failure Murmur waits three seconds before another GPU attempt. The GPU path requires capture exclusion. Headless demo rendering always uses the CPU.

## Verification

Run these commands on Windows.

```powershell
cargo test --locked
cargo test --locked --features gpu-indicator overlay_dcomp
cargo test --locked --features gpu-indicator hardware_indicator -- --ignored --nocapture
```

The last test requires an interactive desktop. It creates a hidden window, exercises duplication, presentation and frame waits, then checks that the same window accepts a layered update. GPU timestamp queries measure a batch of 128 capsule draws with changing audio animation phase. The measurement includes target binding, clear, constants and shading. It excludes capture, presentation, display latency and device startup. The test saves no screen pixels.

Before enabling the feature by default, test a moving background, hover and drag, top and bottom placement, screenshot privacy, monitor unplug, DPI changes, sleep and resume. Check frame intervals and idle memory on both integrated and discrete outputs of a 120 or 240 Hz hybrid laptop. A shader timing alone cannot establish sustained display cadence.
