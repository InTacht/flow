// The C ABI under the FlowEngine Swift module (`src/embed.rs`). Internal:
// apps use `import FlowEngine` (`swift/FlowEngine.swift`), which imports
// this module (`FlowEngineC`) privately.
//
// Errors are returned as strings owned by the caller (NULL when there is
// none); free them with `flow_string_free`. App functions must be called on the
// main thread; trust and package functions on any thread.

#pragma once

#import <UIKit/UIKit.h>
#include <stdbool.h>
#include <stdint.h>

NS_ASSUME_NONNULL_BEGIN

#ifdef __cplusplus
extern "C" {
#endif

/// Frees a string returned by these functions.
void flow_string_free(char *_Nullable s);

/// An embedded flow app.
typedef struct FlowApp FlowApp;

/// Creates an app view with `frame`; it then follows its superview's size.
/// `trace` logs per-commit timings. Free with `flow_app_destroy`.
FlowApp *flow_app_create(CGRect frame, bool trace);

/// The view to add to a hierarchy. Owned by `app`.
UIView *flow_app_view(FlowApp *app);

/// Stops the app, removes its view and frees `app`.
void flow_app_destroy(FlowApp *_Nullable app);

/// Runs a bundle written by `flow build`, replacing the running app; assets
/// are read from `assets` next to it. Bytecode (`bundle.flowc`) only loads from
/// inside the app's own bundle; elsewhere only JS source does. Returns why it
/// cannot, or NULL.
char *_Nullable flow_app_load_bundle(FlowApp *app, const char *path);

/// What the apps `app` loads are granted at most: JSON in the form of
/// `flow.json`'s `capabilities` (NULL: what each app declares). Applies from
/// the next load. Returns why the grant is invalid, or NULL.
char *_Nullable flow_app_set_granted_capabilities(FlowApp *app, const char *_Nullable json);

/// The VM limits of the apps `app` loads next: JS heap (MB), stack (KB),
/// the time budgets (ms) of loading and of every other call into JS, and the
/// node quota; 0 keeps a default.
void flow_app_set_limits(FlowApp *app, uint32_t memory_mb, uint32_t stack_kb, uint32_t load_ms,
                        uint32_t call_ms, uint32_t max_nodes);

/// Whether scroll views make the views of their content only near their
/// viewport (true, the default), or all of it (false), in the running app
/// and the apps `app` loads next.
void flow_app_set_content_culling(FlowApp *app, bool enabled);

/// Gives the address of the apps `app` loads (`UrlScheme.setUrl`) to the
/// system as the current `NSUserActivity`, for Handoff. An address that
/// is no web page needs `<bundle id>.url` in the app's Info.plist
/// `NSUserActivityTypes`. Off by default; applies from the next load.
void flow_app_set_handoff(FlowApp *app, bool handoff);

/// The directory the storage (`flow/storage`) of the apps `app` loads is kept
/// in (`storage.json` in it); NULL: each app's own, `flow/<app id>` in the
/// embedding app's Application Support (the id of `flow.json`, `flow/default`
/// without one). Applies from the next load. Returns why the path is invalid,
/// or NULL.
char *_Nullable flow_app_set_storage_directory(FlowApp *app, const char *_Nullable path);

/// Where an app's caches are kept (`FlowCacheOptions.location`).
enum {
    /// The system's cache directory: `flow` in the app's Caches.
    FLOW_CACHE_LOCATION_SYSTEM = 0,
    /// `FlowCacheOptions.directory`.
    FLOW_CACHE_LOCATION_DIRECTORY = 1,
    /// Nothing on disk.
    FLOW_CACHE_LOCATION_OFF = 2,
};

/// How much one cache keeps (`FlowCacheOptions.images`).
enum {
    /// Its default size (images: 256 MiB).
    FLOW_CACHE_POLICY_DEFAULT = 0,
    /// At most its `_max_mb` megabytes (MiB).
    FLOW_CACHE_POLICY_MAX_SIZE = 1,
    /// Not kept on disk.
    FLOW_CACHE_POLICY_OFF = 2,
};

/// Where the apps keep their caches and how much each keeps. Zeroed, it is
/// the default (the system's directory, default sizes). Set `size` to
/// `sizeof(FlowCacheOptions)`: fields added later read as zero for callers
/// built against this header.
typedef struct {
    uint32_t size;
    /// `FLOW_CACHE_LOCATION_*`.
    uint32_t location;
    /// For `FLOW_CACHE_LOCATION_DIRECTORY`: each app's caches in
    /// `<directory>/<app id>`.
    const char *_Nullable directory;
    /// `FLOW_CACHE_POLICY_*` of the images the apps download.
    uint32_t images;
    /// For `FLOW_CACHE_POLICY_MAX_SIZE`.
    uint32_t images_max_mb;
} FlowCacheOptions;

/// Where the apps `app` loads keep their caches and how much each keeps.
/// Applies from the next load. Returns why `options` are invalid, or NULL.
char *_Nullable flow_app_set_cache(FlowApp *app, const FlowCacheOptions *options);

/// The embedding app's locale, standing in for the user's: a BCP 47 tag or a
/// platform identifier (`zh-Hans-CN`, `en_US`); NULL follows the system's
/// again. Applies at once and to every app loaded later. Returns why `tag` is
/// no locale, or NULL.
char *_Nullable flow_app_set_locale(FlowApp *app, const char *_Nullable tag);

/// The embedding app's text size relative to the default (1.0), standing in
/// for Dynamic Type's; 0 follows the system's again.
void flow_app_set_font_scale(FlowApp *app, float scale);

/// Registers a font file (TrueType, OpenType, WOFF or WOFF2) the host ships,
/// so every app `app` loads can name its family without bundling the file.
/// A font registered before a load is in that app's first frame; one
/// registered while an app runs is used from the next layout. Returns why
/// `bytes` is not a font, or NULL.
char *_Nullable flow_app_register_font(FlowApp *app, const uint8_t *_Nullable bytes, size_t len);

/// The embedding app's theme overrides: a theme file of shadcn/ui's
/// (`{ "cssVars": { "theme": {...}, "light": {...}, "dark": {...} } }`, as
/// `flow.json`'s `"theme"`), whose tokens win over the app's of the same
/// names, light and dark; NULL gives the app its own theme back. Applies at
/// once and to every app loaded later. Returns why the file does not parse,
/// or NULL.
char *_Nullable flow_app_set_theme_overrides(FlowApp *app, const char *_Nullable json);

/// Development: loads from a `flow dev` server (`ws://host:port/ws`) and
/// reloads on every change. Returns an error without development support,
/// or NULL.
char *_Nullable flow_app_connect_dev_server(FlowApp *app, const char *url);

/// Receives fatal app errors on the main thread, replacing the previous
/// handler; `release` (optional) is called with `context` when the handler
/// is replaced or the app destroyed.
void flow_app_set_error_handler(FlowApp *app,
                               void (*_Nullable handler)(void *_Nullable context, const char *message),
                               void *_Nullable context,
                               void (*_Nullable release)(void *_Nullable context));

/// The status bar the running apps asked for, for a host view controller.
UIStatusBarStyle flow_status_bar_style(void);
bool flow_status_bar_hidden(void);
UIStatusBarAnimation flow_status_bar_animation(void);

/// Internal: the bridge behind `FlowAppView.supportedInterfaceOrientations`
/// (`FlowEngine.swift`), which host apps use; 0 when no page asks.
UIInterfaceOrientationMask flow_supported_orientations(void);

/// The keys, revocations and accepted builds that signed packages are
/// verified against.
typedef struct FlowTrust FlowTrust;

/// A trust store kept in `state_dir` (created if needed). On failure
/// returns NULL and sets `*error`. Free with `flow_trust_destroy`.
FlowTrust *_Nullable flow_trust_create(const char *state_dir, char *_Nullable *_Nonnull error);

/// Trusts a root public key (base64, `<name>.pub` of `flow keygen`).
/// Returns why the key is invalid, or NULL.
char *_Nullable flow_trust_add_root(const FlowTrust *trust, const char *public_key);

/// Applies a revocation list (`flow revoke`) signed by a trusted root and
/// newer than the one the store has. Returns why it is refused, or NULL.
char *_Nullable flow_trust_update_revocations(const FlowTrust *trust, const char *json);

void flow_trust_destroy(FlowTrust *_Nullable trust);

/// A verified package, ready to run.
typedef struct FlowPackage FlowPackage;

/// Verifies the signed package at `path`, extracts its assets and accepts
/// its build. Slow for large packages: call it off the main thread. On
/// refusal returns NULL and sets `*error`.
FlowPackage *_Nullable flow_trust_open_package(const FlowTrust *trust, const char *path,
                                             char *_Nullable *_Nonnull error);

/// `flow_trust_open_package` without accepting: the builds accepted before
/// keep verifying, so the host can run the package and accept it with
/// `flow_trust_accept_package` once it proved healthy (or go back to the one
/// it had).
FlowPackage *_Nullable flow_trust_verify_package(const FlowTrust *trust, const char *path,
                                               char *_Nullable *_Nonnull error);

/// Accepts a verified package (older builds of its app are refused from now
/// on); the package is not consumed. Returns why it is refused, or NULL.
char *_Nullable flow_trust_accept_package(const FlowTrust *trust, const FlowPackage *package);

/// The highest build of `app_id` accepted so far, or -1.
int64_t flow_trust_accepted_build(const FlowTrust *trust, const char *app_id);

/// The package's app. Strings are owned by `package`.
const char *flow_package_app_id(const FlowPackage *package);
const char *flow_package_app_name(const FlowPackage *package);
const char *flow_package_app_version(const FlowPackage *package);
uint64_t flow_package_app_build(const FlowPackage *package);
/// The package's SHA-256 (hex), the signing release key's id, the lowest
/// runtime that runs it, when it was signed, and whether its bytecode is
/// compiled for this runtime. Strings are owned by `package`.
const char *flow_package_sha256(const FlowPackage *package);
const char *flow_package_key_id(const FlowPackage *package);
const char *flow_package_min_runtime(const FlowPackage *package);
uint64_t flow_package_signed_at(const FlowPackage *package);
bool flow_package_has_bytecode(const FlowPackage *package);

/// Runs `package`, replacing the running app. Takes `package`.
void flow_app_run_package(FlowApp *app, FlowPackage *package);

/// Frees a package that will not run.
void flow_package_free(FlowPackage *_Nullable package);

/// What a component tells its app (owned by the component).
typedef struct FlowComponentContext FlowComponentContext;

/// What flow calls on a component the app made; every function gets the
/// handle `create` returned. Main thread.
typedef struct {
    /// Makes a component for an element; takes `context`. Returns its handle.
    void *_Nonnull (*_Nonnull create)(void *_Nullable factory, FlowComponentContext *context);
    /// The component's view (owned by the component).
    UIView *_Nonnull (*_Nonnull view)(void *component);
    /// Prop `name` changed: its JSON, or NULL when removed.
    void (*_Nonnull set_prop)(void *component, const char *name, const char *_Nullable json);
    /// JS called `ref.command(name, args)`; `json` is the arguments.
    void (*_Nonnull command)(void *component, const char *name, const char *json);
    /// The element is gone: release the component.
    void (*_Nonnull destroy)(void *component);
    /// The registration is replaced or the app destroyed: release `factory`.
    void (*_Nullable release_factory)(void *_Nullable factory);
} FlowComponentCallbacks;

/// Registers native component `name` (`nativeComponent(name, ...)` in JS)
/// for the elements created from now on.
void flow_app_register_component(FlowApp *app, const char *name, void *_Nullable factory,
                                const FlowComponentCallbacks *callbacks);

/// What flow calls on a component when a prop bound to an animated value
/// moves; every function gets the handle `create` returned. Main thread.
typedef struct {
    /// Prop `name` moved to number `value`.
    void (*_Nonnull set_number)(void *component, const char *name, double value);
    /// Prop `name` moved to color `argb` (0xAARRGGBB).
    void (*_Nonnull set_color)(void *component, const char *name, uint32_t argb);
} FlowComponentAnimationCallbacks;

/// `flow_app_register_component`, with what flow calls when a prop bound to an
/// animated value moves (NULL: those values come as `set_prop` JSON).
void flow_app_register_component_with_animation(FlowApp *app, const char *name, void *_Nullable factory,
                                                const FlowComponentCallbacks *callbacks,
                                                const FlowComponentAnimationCallbacks *_Nullable animated);

/// Emits event `name` with `json` data (NULL: none). Any thread.
void flow_component_emit(const FlowComponentContext *context, const char *name, const char *_Nullable json);

/// The component's own size (points), used where its style leaves a
/// dimension open. Any thread.
void flow_component_set_size(const FlowComponentContext *context, double width, double height);

/// Frees a component's context.
void flow_component_context_free(FlowComponentContext *_Nullable context);

/// A scroll view of the app the host watches (`flow_app_watch_scroll`).
typedef struct FlowScrollHandle FlowScrollHandle;

/// What flow calls on a scroll watcher, with its context. Main thread.
typedef struct {
    /// The scroll view is there (again: a new handle). Free the handle with
    /// `flow_scroll_handle_free`.
    void (*_Nonnull on_attached)(void *_Nullable context, FlowScrollHandle *handle);
    /// The scroll view is gone (deleted, `nativeID` changed or the app
    /// stopped): its handle is dead.
    void (*_Nonnull on_detached)(void *_Nullable context);
    /// The watcher is replaced, removed or the app destroyed: release `context`.
    void (*_Nullable release)(void *_Nullable context);
} FlowScrollWatcherCallbacks;

/// Watches the app's `<Scroll>` whose `nativeID` is `native_id`, for native
/// UI that follows or drives its scrolling in the frame of the scroll,
/// without JS: `on_attached` gets a handle when it is there (at once when it
/// already is). One watcher per `nativeID`; NULL `callbacks` stops watching.
void flow_app_watch_scroll(FlowApp *app, const char *native_id, void *_Nullable context,
                          const FlowScrollWatcherCallbacks *_Nullable callbacks);

/// Whether the scroll view is still the app's, with that `nativeID`. Once it
/// is not, reads give 0 and the rest does nothing.
bool flow_scroll_handle_is_alive(const FlowScrollHandle *handle);
/// The offset (points, from the start of the content).
double flow_scroll_handle_scroll_x(const FlowScrollHandle *handle);
double flow_scroll_handle_scroll_y(const FlowScrollHandle *handle);
/// The content's size (points, at least the viewport's).
double flow_scroll_handle_content_width(const FlowScrollHandle *handle);
double flow_scroll_handle_content_height(const FlowScrollHandle *handle);
/// The visible size (points).
double flow_scroll_handle_viewport_width(const FlowScrollHandle *handle);
double flow_scroll_handle_viewport_height(const FlowScrollHandle *handle);
/// The view the app's content is laid out in (not retained: valid while alive).
UIView *_Nullable flow_scroll_handle_content_view(const FlowScrollHandle *handle);
/// Scrolls by `dx`, `dy` points, clamped, as the user's scroll would.
void flow_scroll_handle_scroll_by(const FlowScrollHandle *handle, double dx, double dy, bool animated);
/// Ends a fling or an animated scroll where it is; nothing at rest.
void flow_scroll_handle_stop_scrolling(const FlowScrollHandle *handle);
/// Calls `on_scroll` on every offset change (`dx` / `dy` positive: the
/// content moved left / up). Returns an id (0: the handle is dead and
/// `release` was called); `release` runs when the listener is removed or the
/// handle dies.
uint64_t flow_scroll_handle_on_scroll(
    const FlowScrollHandle *handle,
    void (*_Nonnull on_scroll)(void *_Nullable context, double scroll_x, double scroll_y, double dx, double dy),
    void *_Nullable context, void (*_Nullable release)(void *_Nullable context));
/// Calls `on_change` when the content gets larger or smaller without a
/// scroll. As `flow_scroll_handle_on_scroll`.
uint64_t flow_scroll_handle_on_content_size_change(
    const FlowScrollHandle *handle,
    void (*_Nonnull on_change)(void *_Nullable context, double content_width, double content_height),
    void *_Nullable context, void (*_Nullable release)(void *_Nullable context));
/// Removes a listener (its `release` runs).
void flow_scroll_handle_remove_listener(const FlowScrollHandle *handle, uint64_t id);
/// Frees a handle.
void flow_scroll_handle_free(FlowScrollHandle *_Nullable handle);

/// The launch parameters of the apps `app` loads from now on (`host.params`,
/// read when an app starts): a JSON object, or NULL for none. Returns why
/// `json` is not a JSON object, or NULL.
char *_Nullable flow_app_set_host_params(FlowApp *app, const char *_Nullable json);

/// Sends event `name` with `json` data (NULL: null) to the running app
/// (`host.on(name, ...)`); kept until it listens to `name`, or for the next
/// app while none runs. Returns why it cannot, or NULL.
char *_Nullable flow_app_send_host_event(FlowApp *app, const char *name, const char *_Nullable json);

/// Hands `url`, one the embedding app was opened with, to the running app
/// (`UrlScheme.on("open")`); before an app runs, the next one loaded gets it.
/// Returns why it cannot, or NULL.
char *_Nullable flow_app_open_url(FlowApp *app, const char *url);

/// A call of the app (`host.call`), answered once from any thread with
/// `flow_host_call_resolve` or `flow_host_call_reject`, which free it.
typedef struct FlowHostCall FlowHostCall;

/// Handles the app's calls (`host.call`) and posts (`host.post`) of `name`,
/// replacing the handler it had; a NULL `handler` removes it. `handler` runs on
/// the main thread with the JSON data and, for a call, the call to answer
/// (NULL for a post). `release` (optional) is called with `context`, on any
/// thread, when the handler is replaced or removed or the app destroyed.
void flow_app_set_host_handler(FlowApp *app, const char *name,
                              void (*_Nullable handler)(void *_Nullable context, const char *json,
                                                        FlowHostCall *_Nullable call),
                              void *_Nullable context,
                              void (*_Nullable release)(void *_Nullable context));

/// Answers `call` with `json` (NULL: null) and frees it. Any thread.
void flow_host_call_resolve(FlowHostCall *call, const char *_Nullable json);

/// Fails `call` with `message` and frees it. Any thread.
void flow_host_call_reject(FlowHostCall *call, const char *message);

/// Frees `call` unanswered: the app's call fails. Any thread.
void flow_host_call_free(FlowHostCall *_Nullable call);

/// Takes the URLs the app opens (`openUrl` of `flow/device`) before the system
/// does, replacing the handler it had; a NULL `handler` removes it. `handler`
/// runs on the main thread with the URL and returns true when the embedding
/// app took it, false for the system to open it. `release` (optional) is called
/// with `context`, on any thread, when the handler is replaced or removed or
/// the app destroyed.
void flow_app_set_open_url_handler(FlowApp *app,
                                  bool (*_Nullable handler)(void *_Nullable context, const char *url),
                                  void *_Nullable context,
                                  void (*_Nullable release)(void *_Nullable context));

#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
