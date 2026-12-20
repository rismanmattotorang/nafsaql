# GPUI assessment for nafs-desktop

Reviewed: `third_party/gpui` (github.com/zed-industries/gpui), commit `b3503fc`
(workspace version `0.3.0`). Source reading only; nothing was compiled for this
review. All paths below are relative to `third_party/gpui/` unless absolute.

## Summary

GPUI at `b3503fc` is a workable base for a native chat client on an Intel Mac
without Xcode: enable `runtime_shaders` on `gpui_platform` and the Metal
shaders are compiled by the OS at window creation instead of by `xcrun metal`
at build time (`crates/gpui_renderer_metal/build.rs`). Windows needs no extra
features (Direct3D 11 + DirectWrite are on by default), but a release build
needs the Windows SDK's `fxc.exe`. The toolchain is pinned to Rust 1.100.0,
edition 2024. The parts a chat UI needs exist: `list` + `ListState` with
`FollowMode::Tail` and `remeasure_items` is built for streaming transcripts;
`cx.spawn` / `background_spawn` / `timer` cover async; Tailwind-style styling,
`svg`, `img`, `tooltip`, `with_animation` are there. What is missing: there is
no ready-made text input or editor widget (you implement `EntityInputHandler`
yourself, following `crates/gpui/examples/input.rs`, which is single-line), no
HTTP implementation (`http_client` is only a trait; the default app client is a
null client), and no bundler (no Info.plist tooling for macOS).

## 1. Crate layout, dependencies, features, toolchain

An app depends on two crates: `crates/gpui` (UI types, entry `src/gpui.rs`)
and `crates/gpui_platform` (backend selection: `application()`, `headless()`,
`current_platform()` in `src/gpui_platform.rs`). `gpui_platform` pulls
`gpui_platform_macos` (+ `gpui_platform_apple`, renderer `gpui_renderer_metal`)
on macOS and `gpui_platform_windows` (renderer `gpui_renderer_d3d11`) on
Windows. `gpui_macros`, `gpui_scheduler`, `gpui_shared_string`, `gpui_util`,
`refineable`, `sum_tree` and `http_client` (package `gpui_http_client`, a trait
only) come in transitively. `gpui_visual_tests` is a headless PNG scene
catalog, not an app dependency. Path-dependency form is in
`docs/src/quick-start.md#from-source`.

Feature facts (from the manifests):

- `gpui` defaults: `["font-kit", "wayland", "x11", "image"]`. `font-kit`,
  `wayland`, `x11` are empty flags on `gpui` itself. `image` enables raster
  decoding (PNG/JPEG/GIF/WebP...). With `default-features = false` and no
  `image`, `DefaultImageDecoder` recognises no raster formats
  (`crates/gpui/src/assets.rs:72-84`); SVG still works.
- `gpui_platform` defaults: `["multithreaded", "image"]` (`multithreaded` only
  matters for wasm). Relevant features: `font-kit` (macOS: required to draw
  glyphs, otherwise text takes space but is invisible, see
  `docs/src/troubleshooting.md#missing-macos-glyphs`), `runtime_shaders`,
  `inspector`, `test-support`, `headless-renderer`.
- On Windows `gpui_platform` always enables
  `gpui_platform_windows/{d3d11,windows-manifest}` (`crates/gpui_platform/Cargo.toml`).
  Nothing to add; `font-kit` is a no-op there (`docs/src/platforms/windows.md`).

**macOS without Xcode.** `crates/gpui_renderer_metal/build.rs` is the only
build script that shells out on macOS. Without `runtime_shaders` it runs
`xcrun metal` / `xcrun metallib`, which the Command Line Tools do not ship
(`docs/src/troubleshooting.md#metal-or-xcode-errors`). With
`runtime_shaders` the build script only runs cbindgen to generate `scene.h`
and writes `stitched_shaders.metal` into `OUT_DIR`. At run time
`MetalRenderer::new_internal` calls
`device.newLibraryWithSource_options_error(SHADERS_SOURCE_FILE, ..)`
(`crates/gpui_renderer_metal/src/metal_renderer.rs:255-266`), so the OS Metal
compiler does the work. Cost: one shader compile each time a renderer is
created (each window and each headless renderer). Alternative for release
builds: build `shaders.metallib` on a CI Mac that has Xcode and point
`GPUI_SHADERS_DIR` at it; the digest in `shaders.sha256` is checked against
the sources (`build.rs` `copy_precompiled_shaders`).

Recommended manifest for `nafs-desktop` (path form; the existing
`/Users/rismanadnan/Downloads/nafs-aql/desktop/Cargo.toml` already uses the
same features via a git `rev` of this commit):

```toml
[dependencies]
anyhow = "1"
gpui = { path = "../third_party/gpui/crates/gpui", default-features = false }     # add features = ["image"] for PNG/JPEG
gpui_platform = { path = "../third_party/gpui/crates/gpui_platform", default-features = false, features = ["font-kit"] }

[target.'cfg(target_os = "macos")'.dependencies]
gpui_platform = { path = "../third_party/gpui/crates/gpui_platform", default-features = false, features = ["font-kit", "runtime_shaders"] }

[dev-dependencies]
gpui = { path = "../third_party/gpui/crates/gpui", default-features = false, features = ["test-support"] }
```

**Toolchain.** `rust-toolchain.toml`: `channel = "1.100.0"`, edition `2024`
(`[workspace.package]`). The code uses `cfg_select!` and async closures
(`AsyncFnOnce`), so older toolchains fail. README: "no guarantees about a
minimum supported Rust version ... tracks the latest stable". 1.100.0 is
installed on this Mac and is pinned in `desktop/rust-toolchain.toml`.

## 2. Bootstrap API

- `gpui_platform::application() -> gpui::Application`.
- `Application::with_quit_mode(self, QuitMode) -> Self`,
  `with_assets(self, impl AssetSource) -> Self`,
  `with_http_client(self, Arc<dyn HttpClient>) -> Self`,
  `run<F: 'static + FnOnce(&mut App)>(self, F)` (`crates/gpui/src/app.rs:256-360`).
  `QuitMode::Default` means `Explicit` on macOS and `LastWindowClosed`
  elsewhere (`app.rs:557`); set `LastWindowClosed` to quit when the window closes.
- `App::open_window<V: 'static + Render>(&mut self, WindowOptions,
  impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static)
  -> Task<anyhow::Result<WindowHandle<V>>>` (`app.rs:1785`). It is
  **asynchronous**: call `.detach_and_log_err(cx)` (trait `TaskExt`, in the
  prelude) or await it. Dropping the pending task cancels the open.
- `WindowOptions` (`crates/gpui/src/platform.rs:3067`): `window_bounds:
  Option<WindowBounds>`, `titlebar: Option<TitlebarOptions>`, `focus`, `show`,
  `kind`, `is_movable`, `app_owns_titlebar_drag`, `is_resizable`,
  `is_minimizable`, `window_min_size`, `window_background:
  WindowBackgroundAppearance` (Opaque/Transparent/Blurred/Mica...),
  `window_decorations`, `app_id`, frame-interval limits, `use_display_p3`.
  Implements `Default`. `TitlebarOptions { title: Option<SharedString>,
  appears_transparent: bool, traffic_light_position: Option<Point<Pixels>> }`.
  For a custom titlebar set `appears_transparent: true` (macOS/Windows) and
  `app_owns_titlebar_drag: true`, then call `window.start_window_move()`.
- Bounds: `Bounds::centered(None, size(px(w), px(h)), cx)` or
  `WindowBounds::centered(None, size, cx)` (`platform.rs:861, 3258`).
- `trait Render: 'static + Sized { fn render(&mut self, window: &mut Window,
  cx: &mut Context<Self>) -> impl IntoElement; }` (`element.rs:173`).
  `RenderOnce` is for owned, stateless components.
- Entities: `cx.new(|cx: &mut Context<T>| T) -> Entity<T>` (trait
  `AppContext`), `entity.update(cx, |t, cx| ..)`, `entity.read(cx) -> &T`,
  `entity.read_with(cx, |t, app| ..)`, `cx.entity()`, `cx.weak_entity()`.
  `WeakEntity::update` returns `anyhow::Result<R>` ("entity released").
- `cx.notify()` marks the view dirty; GPUI redraws on the next frame.
- `cx.listener(|this, event, window, cx| ..)` adapts a method to an element
  callback through a `WeakEntity`; `cx.processor(..)` does the same for
  closures that return a value (holds a strong `Entity`)
  (`crates/gpui/src/app/context.rs:252-275`).
- Actions: `actions!(namespace, [A, B])` makes unit structs; data-carrying
  actions use `#[derive(Clone, PartialEq, serde::Deserialize,
  schemars::JsonSchema, Action)]` (`docs/src/concepts/actions.md`).
  Bind with `cx.bind_keys([KeyBinding::new("secondary-q", Quit, None)])`;
  signature `KeyBinding::new<A: Action>(&'static str, A, Option<&str>)`.
  `secondary` = cmd on macOS, ctrl elsewhere. Handle on elements with
  `.on_action(cx.listener(Self::method))` or globally with
  `cx.on_action(|_: &Quit, cx| cx.quit())` (`app/actions.rs:10`). Scope with
  `.key_context("ChatInput")` + `Some("ChatInput")`.
- Focus: `cx.focus_handle() -> FocusHandle`, `.track_focus(&handle)` on the
  element, `window.focus(&handle, cx)` or `handle.focus(window, cx)`,
  `handle.is_focused(window)`. `trait Focusable { fn focus_handle(&self, cx:
  &App) -> FocusHandle; }` (`window/focus.rs:136`). Actions only reach
  handlers on the focus path.
- Menus: `cx.set_menus([Menu::new("Nafs").items([MenuItem::action("Quit",
  Quit), MenuItem::separator(), MenuItem::submenu(..),
  MenuItem::os_submenu("Services", SystemMenuType::Services)])])`. Register
  the action handler with `cx.on_action` first (`examples/set_menus.rs`).
- Globals: `impl Global for T {}`, `cx.set_global(T)`, `cx.global::<T>()`,
  `cx.update_global`.

## 3. Text input

There is **no** ready-made text field or editor element in GPUI (Zed's editor
lives in Zed, not here). The reference is `crates/gpui/examples/input.rs`
(924 lines): a single-line field. Its structure:

1. A view `TextInput { focus_handle, content, selected_range,
   selection_reversed, marked_range, last_layout: Option<ShapedLine>,
   last_bounds, .. }`.
2. `impl EntityInputHandler for TextInput` (`crates/gpui/src/input.rs:26`).
   Required: `text_for_range`, `selected_text_range`, `marked_text_range`,
   `unmark_text`, `replace_text_in_range`, `replace_and_mark_text_in_range`,
   `bounds_for_range`, `character_index_for_point`. Defaulted: `paste`,
   `selection_bounds_for_range`, `set_selected_text_range`,
   `text_length_utf16`, `accepts_text_input`, `text_input_configuration`,
   `text_input_editable_range`. All ranges are **UTF-16** offsets; convert to
   byte offsets yourself.
3. A custom `Element` (`TextElement`) whose `paint` calls
   `window.handle_input(&focus_handle, ElementInputHandler::new(bounds,
   entity), cx)` (`window.rs:6286`; only takes effect while focused and only
   in the paint phase), paints selection/cursor quads, and stores the shaped
   line for hit-testing.
4. Editing keys are actions, not raw input: `Backspace`, `Delete`, `Left`,
   `Right`, `SelectLeft/Right`, `SelectAll`, `Home`, `End`, `Paste`, `Cut`,
   `Copy`, bound with `KeyBinding::new("backspace", Backspace, None)` etc.
   Printable text and IME composition arrive through
   `replace_text_in_range` / `replace_and_mark_text_in_range`.
5. Call `window.notify_text_input_changed(&focus_handle)` /
   `notify_text_selection_changed` after edits so the platform IME and
   accessibility state stay in sync.

For a **multi-line** chat input:

- Shape with `window.text_system().shape_text(text, font_size, &runs,
  Some(wrap_width), None) -> Result<SmallVec<[WrappedLine; 1]>>`
  (`text_system.rs:941`). `shape_line` panics in debug on `\n`
  (`text_system.rs:896`).
- Hit-test and caret placement with `WrappedLineLayout::position_for_index`,
  `closest_index_for_position` (`text_system/line_layout.rs:847-857`), or use
  `StyledText` + `TextLayout::index_for_position` / `position_for_index`
  (`elements/text.rs:964, 998`).
- Size the element in `request_layout` from the wrapped row count times
  `window.line_height()`, clamped to a max (for example 8 rows), and wrap it in
  an `overflow_y_scroll` container beyond that.
- Bind `enter` to `SendMessage` and `shift-enter` to a `Newline` action under
  the `"ChatInput"` key context. Add `Up`/`Down` actions that move by visual
  row.
- Plan effort: porting `input.rs` to multi-line is the largest single UI task
  (roughly 600-900 lines). The skeleton below takes a shortcut: it registers
  the input handler from a `canvas` overlay and keeps the caret at the end.

## 4. Lists and scrolling

- `list(state: ListState, render_item: impl FnMut(usize, &mut Window, &mut
  App) -> AnyElement + 'static) -> List` (`elements/list.rs:23`). Variable
  heights; only visible items (plus `overdraw`) are rendered.
  `ListState::new(item_count, ListAlignment::{Top,Bottom}, overdraw: Pixels)`.
  This is the fit for the transcript:
  - `state.splice(old_range, count)` when messages are added/removed.
  - `state.remeasure_items(ix..ix + 1)` when a streaming message grows; its
    docs name exactly this case (`list.rs:405-413`).
  - `state.set_follow_mode(FollowMode::Tail)`: auto-scroll while the user is
    at the bottom, stop when they scroll up, resume when they return
    (`list.rs:597`). `is_following_tail()`, `scroll_to_end()` (anchors at the
    item count so a still-growing last item stays pinned), `scroll_to_reveal_item`,
    `set_scroll_handler`, `max_offset_for_scrollbar` /
    `scroll_px_offset_for_scrollbar` for a custom scrollbar
    (`examples/list_example.rs`).
  - `measure_all()` or `with_uniform_item_height(h)` for an accurate
    scrollbar on first frame.
- `uniform_list(id, item_count, Fn(Range<usize>, &mut Window, &mut App) ->
  Vec<R>)` + `UniformListScrollHandle` (`scroll_to_item(ix,
  ScrollStrategy)`, `scroll_to_bottom`). Fixed row height: use it for the
  sidebar conversation list once it grows past a few dozen entries.
- Plain `div().id("x").overflow_y_scroll()` (requires an `id`) with
  `.track_scroll(&ScrollHandle)`; `ScrollHandle::scroll_to_bottom`,
  `scroll_to_item`, `set_offset`, `offset`, `max_offset`
  (`elements/interactivity.rs:3843-3990`). Renders every child, so keep it
  for short panels (settings, a single long message body).

## 5. Async, networking, animation

- `Context<T>::spawn(async move |this: WeakEntity<T>, cx: &mut AsyncApp| ..)
  -> Task<R>` runs on the UI thread (`app/context.rs:233`);
  `cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| ..)`
  when window access is needed. `App::spawn(async move |cx| ..)`.
- `cx.background_spawn(fut)` (trait `AppContext`, needs `Send + 'static`) and
  `cx.background_executor().spawn(fut)` / `.spawn_blocking(closure)` /
  `.timer(Duration)` (`executor.rs:147-210`).
- `Task<T>`: dropping cancels at the next `.await`; `.detach()`; for
  `Task<Result<..>>`, `.detach_and_log_err(cx)`. Store the stream task in a
  field so dropping the view or replacing the field stops the stream.
- `AsyncApp` methods panic if the app has been released; `WeakEntity::update`
  returns `Err` if the view is gone, so use `?` and let the task end.

**HTTP / SSE.** `crates/http_client` defines `trait HttpClient: Send + Sync {
fn send(&self, http::Request<AsyncBody>) -> BoxFuture<'static,
Result<Response<AsyncBody>>>; .. }` and `AsyncBody` implements
`futures::AsyncRead`, so a streaming body is possible in principle, but the
crate ships no implementation: `Application::with_platform` installs
`NullHttpClient` (`app.rs:256`), and the examples use `FakeHttpClient`. GPUI's
executors are not tokio, so `reqwest` futures must not be polled directly on
them (hyper needs a tokio reactor). Recommended bridge, using crates already
in `rust/Cargo.toml` (`reqwest 0.13.5` with `stream`, `eventsource-stream
0.2.3`, `tokio`):

```rust
struct Net(tokio::runtime::Runtime);            // multi_thread, worker_threads(1), enable_all
impl gpui::Global for Net {}

fn start_stream(&mut self, body: serde_json::Value, ix: usize, cx: &mut Context<Self>) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
    cx.global::<Net>().0.spawn(async move {     // runs on tokio
        let resp = reqwest::Client::new().post(URL).json(&body).send().await?;
        let mut events = resp.bytes_stream().eventsource();
        while let Some(ev) = events.next().await {
            let ev = ev?;
            if ev.data == "[DONE]" || tx.unbounded_send(ev.data).is_err() { break; }
        }
        anyhow::Ok(())                           // receiver dropped => connection dropped
    });
    self.stream = Some(cx.spawn(async move |this, cx| {   // runs on the GPUI UI thread
        while let Some(data) = rx.next().await {
            let delta = parse_delta(&data);
            this.update(cx, |this, cx| {
                this.messages[ix].text.push_str(&delta);
                this.list.remeasure_items(ix..ix + 1);
                cx.notify();
            })?;
        }
        anyhow::Ok(())
    }));
}
```

`futures::channel::mpsc` is executor-agnostic, so the GPUI side awaits it
directly. Several `notify()` calls inside one frame coalesce into one redraw.
A lighter alternative with no tokio: a blocking client (`ureq`) inside
`background_executor().spawn_blocking`, sending lines through the same
channel; it cannot be interrupted mid-read, only when the next send fails.

**Animation.** `AnimationExt::with_animation(self, id, Animation, |el,
delta: f32| el)` on any `IntoElement` (`elements/animation.rs:146`);
`Animation::new(Duration).repeat().with_easing(pulsating_between(0.3, 1.0))`,
easings `ease_in_out`, `bounce`, `linear`, `ease_out_quint` in
`easing.rs`. Respects `App::reduce_motion()` automatically. For manual
frame-driven work: `window.request_animation_frame()` (`window.rs:3016`;
check `cx.reduce_motion()` first) or `cx.on_next_frame(window, |this,
window, cx| ..)`. Timers: `cx.background_executor().timer(d).await`.
Example: `examples/animation.rs`, `examples/svg_animation.rs`.

## 6. Styling

- Tailwind-like methods on `Styled` (`crates/gpui/src/styled.rs`, generated by
  `crates/gpui_macros/src/styles.rs`): `flex`, `flex_col`, `flex_1`,
  `items_center`, `justify_between`, `gap_2`, `p_4`, `px_2`, `py_1`, `m_*`,
  `w(px(..))`, `w_full`, `h_full`, `size_full`, `min_w`, `max_w`, `relative`,
  `absolute`, `inset_0`, `top_*`, `border_1`, `border_t_1`, `border_color`,
  `rounded_{xs,sm,md,lg,xl,2xl,3xl,full}`, `shadow_{2xs,xs,sm,md,lg,xl,2xl,none}`,
  `bg`, `text_color`, `text_{xs,sm,base,lg,xl,2xl,3xl}`, `text_size`,
  `font_weight`, `font_family`, `line_height`, `italic`, `truncate`,
  `text_ellipsis`, `line_clamp`, `whitespace_normal/nowrap`, `opacity`,
  `overflow_hidden`, grid (`grid`, `grid_cols`, `col_span`), `cursor_pointer`.
  Conditional styling: `.when(cond, |el| ..)` (`FluentBuilder`, prelude).
- States: `.hover(|s| s.bg(..))`, `.active(..)`, `.group("g")` +
  `.group_hover("g", ..)`, `.focus(..)`, `.focus_visible(..)`.
- Colors: `rgb(0xRRGGBB)`, `rgba(0xRRGGBBAA)` -> `Rgba`; `hsla(h, s, l, a)`
  -> `Hsla` (`color.rs:15, 21, 427`); `Hsla::opacity`, `alpha`, `blend`;
  named `black()`, `white()`, `red()`, `transparent_black()`;
  `linear_gradient(..)`.
- Fonts: default family `.SystemUIFont` (`style.rs:461`, maps to SF on macOS,
  Segoe UI on Windows) and default text color **black**: set `text_color` on
  the root. Bundle fonts with `cx.text_system().add_fonts(vec![Cow::Borrowed(bytes)])`
  (the repo ships IBM Plex Sans and Lilex under `assets/fonts`).
- `svg().path("icons/send.svg").size_4().text_color(..)` loads through the
  `AssetSource` given to `with_assets`; SVGs are monochrome-tinted by
  `text_color`. `img(src)`: `&str`/`String` that is a URI goes through the HTTP
  client, otherwise it is an embedded asset path; `PathBuf`/`&Path` load from
  disk; `Arc<Image>` from bytes (`assets/image_source.rs`).
- Tooltips: `.tooltip(|window, cx| cx.new(|_| MyTooltip(..)).into())` on an
  element with an `id` (returns `AnyView`).
- Dark/light: `window.appearance()` / `cx.window_appearance()` ->
  `WindowAppearance::{Light, VibrantLight, Dark, VibrantDark}`;
  `cx.observe_window_appearance(window, |this, window, cx| ..)`
  (`app/context.rs:452`). Pattern: a `Theme` struct of `Hsla` tokens stored as
  a `Global`, swapped on appearance change, read in `render` with
  `cx.global::<Theme>()`.

## 7. Testing

- Dev-dependency `gpui` with `features = ["test-support"]`; no
  `gpui_platform` and no display needed (`.agents/skills/gpui-test/SKILL.md`).
- `#[gpui::test] fn t(cx: &mut TestAppContext)` or `async fn`. Also accepts
  `StdRng`, `BackgroundExecutor`; attributes `iterations = N`, `seed = N`;
  env `SEED`, `ITERATIONS`, `PENDING_TRACES=1`.
- `TestAppContext`: `cx.new(..)`, `entity.update(cx, ..)`,
  `entity.read_with(cx, ..)`, `cx.run_until_parked()`,
  `cx.executor().advance_clock(d)`,
  `cx.add_window_view(|window, cx| View::new(cx)) -> (Entity<V>, &mut VisualTestContext)`.
  `VisualTestContext`: `simulate_keystrokes("enter")`,
  `simulate_input("hello")`, `simulate_click`, `update(|window, cx| ..)`.
- Real network I/O inside a test fails with "Parking forbidden"; put the
  HTTP side behind a trait and use a fake, or call `allow_parking()`.
- Never assert wall-clock time or sleep (AGENTS.md "Tests and benchmarks").
- Headless screenshots: `HeadlessAppContext::with_platform(
  gpui_platform::current_text_system(), Arc::new(assets),
  gpui_platform::current_headless_renderer)`, `open_window(size, |window,
  cx| ..)`, then `capture_screenshot(window.into()) -> Result<BgraImage>`
  (`crates/gpui/src/app/headless_app_context.rs:65-180`). Needs
  `gpui` `test-support` and `gpui_platform` features `headless-renderer` +
  `text-system`. `crates/gpui_visual_tests/src/render.rs` is a full worked
  example (`SceneRenderer::new`, `capture_rgba` converting BGRA to PNG).
  On macOS this renders through Metal offscreen (with `runtime_shaders` it
  compiles shaders at renderer creation); on Windows through D3D11. There is
  also `VisualTestAppContext` (real macOS platform, off-screen window at
  -10000,-10000).

## 8. Gotchas

Items already covered above: `open_window` is a task (section 2),
`QuitMode::Default` on macOS (section 2), `font-kit` for visible text and
`runtime_shaders` for no-Xcode builds (section 1), `shape_line` vs
`shape_text` (section 3).

1. No app bundler and no Info.plist tooling in the repo. Unbundled behaviour
   (from source): system notifications are disabled with a log line
   (`gpui_platform_macos/src/system_notifications.rs:104`), URL-scheme
   registration fails (`platform.rs:813`), and the app menu is clickable only
   because `Regular` activation is applied late (`platform.rs:544`). For a
   `.app`, bundle by hand or with `cargo-bundle`: `Contents/Info.plist`
   (CFBundleIdentifier, CFBundleExecutable, CFBundleName,
   NSHighResolutionCapable, LSMinimumSystemVersion) and `Contents/MacOS/<bin>`;
   `codesign -s -` (ad-hoc) works with the Command Line Tools. These plist
   keys are standard macOS practice, not listed in the repo.
2. Windows: MSVC toolchain only (GNU not covered); a release build compiles
   HLSL with `fxc.exe` from the Windows SDK (set `GPUI_FXC_PATH` if not found);
   debug builds don't need it (`docs/src/platforms/windows.md`).
   `windows-manifest` embeds a manifest via `embed-resource` (SDK `rc.exe`).
   Add `#![cfg_attr(windows, windows_subsystem = "windows")]` to avoid a
   console window (standard Rust practice). D3D11-capable GPU required.
3. Cargo ignores `[patch]` from dependencies; the README's optional patches
   are not needed for macOS/Windows without `screen-capture`.
4. First build needs network: `font-kit` and `wasm_thread` are git
   dependencies of the gpui workspace, and Cargo resolves all targets into the
   lockfile. The app's `Cargo.lock` is independent of
   `third_party/gpui/Cargo.lock`; copy the latter as a starting point to get
   the versions GPUI was tested with.
5. Do not update `App` synchronously from OS callbacks; keep blocking calls
   off the UI thread (AGENTS.md "Platform backends").
6. Tasks and callbacks stored on an entity should capture `WeakEntity`, not
   `Entity` (AGENTS.md "Rendering and caching"). `cx.listener` is weak;
   `cx.processor` is strong (fine for per-frame use).
7. Element ids must be unique among siblings that keep state
   (`.id(("conv", ix))`); `on_click`, tooltips and `overflow_*_scroll` need
   an id.
8. Pre-1.0: breaking API changes between releases. Pin the commit
   (`desktop/Cargo.toml` pins `b3503fcd...`).

## 9. Skeleton

Every name below was checked against the source at `b3503fc` (it has not been
compiled). About 165 lines plus a 10-line test; longer than the 60-120
asked for because a working IME input handler needs the 8 required
`EntityInputHandler` methods.

```rust
use std::{ops::Range, time::Duration};

use gpui::{
    App, Bounds, ElementInputHandler, EntityInputHandler, FocusHandle, FollowMode, KeyBinding,
    ListAlignment, ListState, Pixels, Point, QuitMode, Task, TitlebarOptions, UTF16Selection,
    Window, WindowAppearance, WindowBounds, WindowOptions, actions, canvas, div, list,
    prelude::*, px, rgb, size,
};

actions!(nafs, [SendMessage, Newline, Backspace, Quit]);

struct Message { from_user: bool, text: String }

struct ChatView {
    focus: FocusHandle,
    conversations: Vec<&'static str>,
    active: usize,
    messages: Vec<Message>,
    list: ListState,
    draft: String,
    marked: Option<Range<usize>>, // IME composition, byte range in `draft`
    busy: bool,
    _stream: Option<Task<anyhow::Result<()>>>, // dropping it cancels the stream
}

impl ChatView {
    fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(512.));
        list.set_follow_mode(FollowMode::Tail);
        Self { focus: cx.focus_handle(), conversations: vec!["New chat", "Notes"], active: 0,
               messages: Vec::new(), list, draft: String::new(), marked: None, busy: false, _stream: None }
    }

    fn push(&mut self, from_user: bool, text: String) -> usize {
        let ix = self.messages.len();
        self.messages.push(Message { from_user, text });
        self.list.splice(ix..ix, 1);
        ix
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let prompt = std::mem::take(&mut self.draft);
        if prompt.trim().is_empty() || self.busy { return; }
        self.push(true, prompt.clone());
        let ix = self.push(false, String::new());
        self.busy = true;
        self._stream = Some(cx.spawn(async move |this, cx| {
            // Off the UI thread. Real code: receive SSE deltas from a channel (section 5).
            let reply = cx.background_spawn(async move { format!("You said: {prompt}. ").repeat(3) }).await;
            for word in reply.split_inclusive(' ') {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                this.update(cx, |this, cx| {
                    this.messages[ix].text.push_str(word);
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                })?;
            }
            this.update(cx, |this, cx| { this.busy = false; cx.notify(); })
        }));
        cx.notify();
    }

    fn send(&mut self, _: &SendMessage, _: &mut Window, cx: &mut Context<Self>) { self.submit(cx) }
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) { self.draft.push('\n'); cx.notify() }
    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) { self.draft.pop(); cx.notify() }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
        let (bg, fg, panel) = if dark { (rgb(0x1e1e2e), rgb(0xcdd6f4), rgb(0x181825)) }
                              else { (rgb(0xffffff), rgb(0x1e1e2e), rgb(0xeff1f5)) };
        let (entity, focus) = (cx.entity(), self.focus.clone());
        div().size_full().flex().bg(bg).text_color(fg).text_sm()
            .child(div().w(px(220.)).h_full().p_2().flex().flex_col().gap_1().bg(panel)
                .children(self.conversations.iter().enumerate().map(|(ix, title)| {
                    div().id(("conv", ix)).px_2().py_1().rounded_md().cursor_pointer()
                        .when(ix == self.active, |d| d.bg(rgb(0x585b70)))
                        .hover(|s| s.bg(rgb(0x45475a)))
                        .on_click(cx.listener(move |this, _, _, cx| { this.active = ix; cx.notify() }))
                        .child(*title)
                })))
            .child(div().flex_1().h_full().flex().flex_col()
                .child(list(self.list.clone(), cx.processor(|this, ix: usize, _, _| {
                    let m = &this.messages[ix];
                    div().px_4().py_2()
                        .child(div().p_3().rounded_lg().when(m.from_user, |d| d.bg(rgb(0x313244)))
                            .child(m.text.clone()))
                        .into_any_element()
                })).flex_1())
                .child(div().flex().gap_2().p_3().border_t_1().border_color(panel)
                    .child(div().id("input").flex_1().p_2().rounded_md().border_1().border_color(rgb(0x585b70))
                        .key_context("ChatInput").track_focus(&self.focus).relative()
                        .on_action(cx.listener(Self::send))
                        .on_action(cx.listener(Self::newline))
                        .on_action(cx.listener(Self::backspace))
                        .on_click(cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))
                        .child(if self.draft.is_empty() { "Ask something".to_string() } else { self.draft.clone() })
                        // Registers the platform text-input (IME) handler while focused.
                        .child(canvas(|_, _, _| (), move |bounds, (), window, cx| {
                            window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                        }).absolute().inset_0()))
                    .child(div().id("send").px_4().py_2().rounded_md().bg(rgb(0x89b4fa))
                        .text_color(rgb(0x11111b)).cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                        .child(if self.busy { "..." } else { "Send" }))))
    }
}

impl EntityInputHandler for ChatView { // caret is always at the end in this skeleton
    fn text_for_range(&mut self, r: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        Some(self.draft[byte_ix(&self.draft, r.start)..byte_ix(&self.draft, r.end)].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.draft.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| u16_ix(&self.draft, r.start)..u16_ix(&self.draft, r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) { self.marked = None }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.replace_and_mark_text_in_range(r, text, None, w, cx);
        self.marked = None;
    }
    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let end = self.draft.len();
        let r = r.map(|r| byte_ix(&self.draft, r.start)..byte_ix(&self.draft, r.end))
            .or(self.marked.clone()).unwrap_or(end..end);
        self.draft.replace_range(r.clone(), text);
        self.marked = (!text.is_empty()).then(|| r.start..r.start + text.len());
        cx.notify();
    }
    fn bounds_for_range(&mut self, _: Range<usize>, b: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> { Some(b) }
    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> { None }
}

fn byte_ix(s: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() { if n >= utf16 { return i; } n += c.len_utf16(); }
    s.len()
}
fn u16_ix(s: &str, byte: usize) -> usize { s[..byte].encode_utf16().count() }

fn main() {
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("enter", SendMessage, Some("ChatInput")),
            KeyBinding::new("shift-enter", Newline, Some("ChatInput")),
            KeyBinding::new("backspace", Backspace, Some("ChatInput")),
            KeyBinding::new("secondary-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("Nafs-Aql".into()), ..Default::default() }),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(ChatView::new);
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            },
        ).detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn streams_a_reply(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| ChatView::new(cx));
        view.update(cx, |v, cx| { v.draft = "hi".into(); v.submit(cx) });
        for _ in 0..100 { cx.executor().advance_clock(Duration::from_millis(30)); cx.run_until_parked(); }
        view.read_with(cx, |v, _| assert!(v.messages[1].text.starts_with("You said: hi")));
    }
}
```

What the skeleton leaves out, to add next: caret movement, selection,
clipboard (`Paste` action via `cx.read_from_clipboard().and_then(|i| i.text())`),
a painted caret, wrapped hit-testing (section 3), a menu bar (section 2), the
tokio/reqwest SSE bridge (section 5), and a `Theme` global (section 6).
