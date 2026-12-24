//! Window management module
//!
//! Provides a convenient abstraction over winit for window creation and event handling.

pub mod event;
pub mod frame_io;
mod ime;
pub mod settings;
mod surface_size;

pub use event::{Cursor, Event, ImeEvent, Key, Modifiers, MouseButton};
pub use frame_io::{FrameInput, FrameOutput, ResizeEdge, Viewport, WindowCommand};
pub use ime::ImeRequest;
pub(crate) use ime::{drop_echoes, ImeFilter, WindowIme};
use ime::{platform_event, takes_single_spot, window_area, ImeCommand};
pub use settings::WindowSettings;
pub use surface_size::fit_surface_size;

use crate::context::WgpuContext;
use crate::core::texture::DepthTexture;
use crate::core::RenderTarget;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

/// A window with GPU rendering context.
pub struct Window {
    settings: WindowSettings,
}

impl Window {
    /// Create a new window with the given settings.
    pub fn new(settings: WindowSettings) -> anyhow::Result<Self> {
        Ok(Self { settings })
    }

    /// Run the render loop with a callback.
    ///
    /// The callback receives a `FrameInput` and should return a `FrameOutput`.
    pub fn render_loop<F, S>(self, state_init: S, callback: F) -> anyhow::Result<()>
    where
        F: FnMut(&mut S, FrameInput<'_>) -> FrameOutput + 'static,
        S: 'static,
    {
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);

        let mut app = App {
            settings: self.settings,
            state: Some(state_init),
            callback: Some(callback),
            graphics: None,
            events: Vec::new(),
            start_time: std::time::Instant::now(),
            last_frame_time: std::time::Instant::now(),
            mouse_position: (0.0, 0.0),
            modifiers: Modifiers::default(),
            cursor: Cursor::Default,
            ime: WindowIme::default(),
        };

        event_loop.run_app(&mut app)?;
        Ok(())
    }
}

struct Graphics {
    window: Arc<winit::window::Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    ctx: WgpuContext,
    depth_texture: DepthTexture,
    window_size: PhysicalSize<u32>,
}

impl Graphics {
    fn surface_coordinates(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            x * (self.config.width as f32 / self.window_size.width.max(1) as f32),
            y * (self.config.height as f32 / self.window_size.height.max(1) as f32),
        )
    }
}

// Prefer matching the client area to the swapchain; a compositor may decline (e.g. fullscreen).
fn bounded_window_size(
    window: &winit::window::Window,
    size: PhysicalSize<u32>,
    max_dimension: u32,
) -> (PhysicalSize<u32>, PhysicalSize<u32>) {
    let (width, height) = fit_surface_size(size.width, size.height, max_dimension);
    let fitted = PhysicalSize::new(width, height);
    if size.width > max_dimension || size.height > max_dimension {
        if let Some(actual) = window.request_inner_size(fitted) {
            let (width, height) = fit_surface_size(actual.width, actual.height, max_dimension);
            return (actual, PhysicalSize::new(width, height));
        }
    }
    (size, fitted)
}

struct App<S, F> {
    settings: WindowSettings,
    state: Option<S>,
    callback: Option<F>,
    graphics: Option<Graphics>,
    events: Vec<Event>,
    start_time: std::time::Instant,
    last_frame_time: std::time::Instant,
    mouse_position: (f32, f32),
    modifiers: Modifiers,
    cursor: Cursor,
    ime: WindowIme,
}

fn apply_ime(graphics: &Graphics, commands: Vec<ImeCommand>) {
    use winit::raw_window_handle::HasWindowHandle;
    let window = &graphics.window;
    for command in commands {
        match command {
            ImeCommand::Allow => window.set_ime_allowed(true),
            ImeCommand::Disallow => window.set_ime_allowed(false),
            ImeCommand::Area(request) => {
                let x11 = window
                    .window_handle()
                    .is_ok_and(|handle| takes_single_spot(handle.as_raw()));
                let ((x, y), (width, height)) = window_area(
                    request,
                    (graphics.config.width, graphics.config.height),
                    (graphics.window_size.width, graphics.window_size.height),
                    x11,
                );
                window.set_ime_cursor_area(
                    winit::dpi::PhysicalPosition::new(x, y),
                    PhysicalSize::new(width, height),
                );
            }
        }
    }
}

fn handle_close_request(
    defer_close: bool,
    events: &mut Vec<Event>,
    exit: impl FnOnce(),
    redraw: impl FnOnce(),
) {
    if defer_close {
        events.push(Event::CloseRequested);
        redraw();
    } else {
        exit();
    }
}

impl<S, F> ApplicationHandler for App<S, F>
where
    F: FnMut(&mut S, FrameInput<'_>) -> FrameOutput + 'static,
    S: 'static,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }

        let window_attrs = winit::window::WindowAttributes::default()
            .with_title(&self.settings.title)
            .with_inner_size(winit::dpi::LogicalSize::new(
                self.settings.size.0,
                self.settings.size.1,
            ))
            .with_resizable(self.settings.resizable)
            .with_decorations(self.settings.decorations)
            .with_maximized(self.settings.maximized)
            .with_fullscreen(
                self.settings
                    .fullscreen
                    .then_some(winit::window::Fullscreen::Borderless(None)),
            );

        let window_attrs = match self.settings.min_size {
            Some((width, height)) => {
                window_attrs.with_min_inner_size(winit::dpi::LogicalSize::new(width, height))
            }
            None => window_attrs,
        };

        let window = Arc::new(
            event_loop
                .create_window(window_attrs)
                .expect("Failed to create window"),
        );

        // Create wgpu instance and surface
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ));

        let surface = instance
            .create_surface(Arc::clone(&window))
            .expect("Failed to create surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("Failed to find suitable GPU adapter");

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("sard device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
        }))
        .expect("Failed to create device");

        let ctx = WgpuContext::new(device, queue);

        let max_dimension = ctx.device.limits().max_texture_dimension_2d;
        window.set_max_inner_size(Some(PhysicalSize::new(max_dimension, max_dimension)));
        let (window_size, surface_size) =
            bounded_window_size(&window, window.inner_size(), max_dimension);
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .find(|f| f.is_srgb())
            .copied()
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: surface_size.width,
            height: surface_size.height,
            present_mode: if self.settings.vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            },
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        surface.configure(&ctx.device, &config);

        let depth_texture =
            DepthTexture::new(&ctx, config.width, config.height, Some("depth texture"));

        self.events.push(Event::Focused {
            focused: window.has_focus(),
        });
        self.graphics = Some(Graphics {
            window,
            surface,
            config,
            ctx,
            depth_texture,
            window_size,
        });

        self.start_time = std::time::Instant::now();
        self.last_frame_time = std::time::Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };

        let modifiers = self.modifiers;

        match event {
            WindowEvent::CloseRequested => {
                handle_close_request(
                    self.settings.defer_close,
                    &mut self.events,
                    || event_loop.exit(),
                    || graphics.window.request_redraw(),
                );
            }
            WindowEvent::Focused(focused) => self.events.push(Event::Focused { focused }),
            WindowEvent::ModifiersChanged(m) => {
                let st = m.state();
                self.modifiers = Modifiers {
                    shift: st.shift_key(),
                    ctrl: st.control_key(),
                    alt: st.alt_key(),
                };
            }
            WindowEvent::Resized(size) => {
                let surface_size = if size.width > 0 && size.height > 0 {
                    let max_dimension = graphics.ctx.device.limits().max_texture_dimension_2d;
                    let (window_size, surface_size) =
                        bounded_window_size(&graphics.window, size, max_dimension);
                    graphics.window_size = window_size;
                    if (graphics.config.width, graphics.config.height)
                        != (surface_size.width, surface_size.height)
                    {
                        graphics.config.width = surface_size.width;
                        graphics.config.height = surface_size.height;
                        graphics
                            .surface
                            .configure(&graphics.ctx.device, &graphics.config);
                        graphics.depth_texture.resize(
                            &graphics.ctx,
                            surface_size.width,
                            surface_size.height,
                        );
                    }
                    surface_size
                } else {
                    size
                };
                self.events.push(Event::Resize {
                    width: surface_size.width,
                    height: surface_size.height,
                });
            }
            WindowEvent::CursorMoved { position, .. } => {
                let old_position = self.mouse_position;
                self.mouse_position = (position.x as f32, position.y as f32);
                let delta = (
                    self.mouse_position.0 - old_position.0,
                    self.mouse_position.1 - old_position.1,
                );
                self.events.push(Event::MouseMotion {
                    delta: graphics.surface_coordinates(delta),
                    position: graphics.surface_coordinates(self.mouse_position),
                    modifiers,
                    handled: false,
                });
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    _ => return,
                };
                match state {
                    winit::event::ElementState::Pressed => {
                        self.events.push(Event::MousePress {
                            button,
                            position: graphics.surface_coordinates(self.mouse_position),
                            modifiers,
                            handled: false,
                        });
                    }
                    winit::event::ElementState::Released => {
                        self.events.push(Event::MouseRelease {
                            button,
                            position: graphics.surface_coordinates(self.mouse_position),
                            modifiers,
                            handled: false,
                        });
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    winit::event::MouseScrollDelta::LineDelta(x, y) => (x * 20.0, y * 20.0),
                    winit::event::MouseScrollDelta::PixelDelta(pos) => {
                        graphics.surface_coordinates((pos.x as f32, pos.y as f32))
                    }
                };
                self.events.push(Event::MouseWheel {
                    delta,
                    position: graphics.surface_coordinates(self.mouse_position),
                    modifiers,
                    handled: false,
                });
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                let pressed = matches!(key_event.state, winit::event::ElementState::Pressed);
                if let Some(key) = Key::from_winit(&key_event.logical_key) {
                    self.events
                        .extend(key_change(key, pressed, key_event.repeat, modifiers));
                }

                // Emit composed text (shift/layout-correct) for text fields. Filter
                // control characters so Backspace/Enter stay on the `KeyPress` path.
                if pressed && (!modifiers.ctrl || modifiers.alt) {
                    if let Some(text) = key_event.text.as_ref() {
                        let text: String = text.chars().filter(|c| !c.is_control()).collect();
                        if !text.is_empty() {
                            self.events.push(Event::Text { text });
                        }
                    }
                }
            }
            WindowEvent::Ime(ime) => self.events.push(platform_event(ime)),
            WindowEvent::RedrawRequested => {
                let now = std::time::Instant::now();
                let elapsed_time = (now - self.start_time).as_secs_f64();
                let delta_time = (now - self.last_frame_time).as_secs_f64();
                self.last_frame_time = now;

                let surface_texture = match graphics.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        graphics
                            .surface
                            .configure(&graphics.ctx.device, &graphics.config);
                        return;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => return,
                    wgpu::CurrentSurfaceTexture::Validation => {
                        tracing::error!("surface validation error");
                        return;
                    }
                };

                let view = surface_texture
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());

                let viewport = Viewport {
                    x: 0,
                    y: 0,
                    width: graphics.config.width,
                    height: graphics.config.height,
                };

                let events = self.ime.take_events(&mut self.events);

                let frame_input = FrameInput {
                    events,
                    elapsed_time,
                    delta_time,
                    viewport,
                    ctx: &graphics.ctx,
                    surface_view: &view,
                    depth_texture: &graphics.depth_texture,
                    surface_format: graphics.config.format,
                    maximized: graphics.window.is_maximized(),
                    scale_factor: graphics.window.scale_factor(),
                };

                let state = self.state.as_mut().expect("State should exist");
                let callback = self.callback.as_mut().expect("Callback should exist");
                let output = (callback)(state, frame_input);

                graphics.ctx.queue.present(surface_texture);

                let commands = self.ime.update(output.ime);
                apply_ime(graphics, commands);

                if let Some(cursor) = output.cursor {
                    if cursor != self.cursor {
                        self.cursor = cursor;
                        graphics.window.set_cursor(cursor.to_winit());
                    }
                }
                for command in output.window {
                    let w = &graphics.window;
                    match command {
                        WindowCommand::DragMove | WindowCommand::DragResize(_) => {
                            let r = match command {
                                WindowCommand::DragResize(edge) => {
                                    w.drag_resize_window(edge.to_winit())
                                }
                                _ => w.drag_window(),
                            };
                            if let Err(e) = r {
                                tracing::debug!("window drag: {e}");
                            }
                            // The OS move / size loop eats the button release, so the
                            // frame callback would otherwise see the button held forever.
                            self.events.push(Event::MouseRelease {
                                button: MouseButton::Left,
                                position: graphics.surface_coordinates(self.mouse_position),
                                modifiers: self.modifiers,
                                handled: false,
                            });
                        }
                        WindowCommand::Minimize => w.set_minimized(true),
                        WindowCommand::ToggleMaximize => w.set_maximized(!w.is_maximized()),
                        WindowCommand::Close => event_loop.exit(),
                    }
                }

                if output.exit {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(graphics) = &self.graphics {
            graphics.window.request_redraw();
        }
    }
}

/// Create a render target from frame input.
pub fn screen_target<'a>(input: &'a FrameInput<'a>) -> RenderTarget<'a> {
    RenderTarget::from_surface(
        input.ctx,
        input.surface_view,
        Some(input.depth_texture),
        input.viewport.width,
        input.viewport.height,
        input.surface_format,
    )
}

/// The event a key going down or coming up makes. A held Enter is one press:
/// auto-repeat must not submit, or submit again the field that the focus or an
/// interruption has brought under it.
fn key_change(key: Key, pressed: bool, repeat: bool, modifiers: Modifiers) -> Option<Event> {
    let handled = false;
    match pressed {
        true if repeat && key == Key::Enter => None,
        true => Some(Event::KeyPress {
            key,
            modifiers,
            handled,
        }),
        false => Some(Event::KeyRelease {
            key,
            modifiers,
            handled,
        }),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_enter_does_not_repeat() {
        use super::{key_change, Event, Key, Modifiers};
        let press = |key, repeat| {
            matches!(
                key_change(key, true, repeat, Modifiers::default()),
                Some(Event::KeyPress { .. })
            )
        };
        assert!(!press(Key::Enter, true));
        assert!(press(Key::Enter, false));
        assert!(press(Key::Backspace, true));
        assert!(press(Key::Left, true));
        assert!(matches!(
            key_change(Key::Enter, false, false, Modifiers::default()),
            Some(Event::KeyRelease { .. })
        ));
    }

    use super::*;

    #[test]
    fn default_close_exits_without_queuing_or_redrawing() {
        let settings = WindowSettings::default();
        assert!(!settings.defer_close);
        let mut events = Vec::new();
        let mut exits = 0;
        let mut redraws = 0;
        handle_close_request(
            settings.defer_close,
            &mut events,
            || exits += 1,
            || redraws += 1,
        );
        assert_eq!(exits, 1);
        assert_eq!(redraws, 0);
        assert!(events.is_empty());
    }

    #[test]
    fn deferred_close_queues_app_event_and_redraws_without_exiting() {
        let settings = WindowSettings::new().defer_close(true);
        let mut events = vec![Event::Resize {
            width: 320,
            height: 240,
        }];
        let mut exits = 0;
        let mut redraws = 0;
        handle_close_request(
            settings.defer_close,
            &mut events,
            || exits += 1,
            || redraws += 1,
        );
        assert_eq!(exits, 0);
        assert_eq!(redraws, 1);
        let callback_events = std::mem::take(&mut events);
        assert!(events.is_empty());
        assert_eq!(callback_events.len(), 2);
        assert!(matches!(callback_events[0], Event::Resize { .. }));
        assert!(matches!(callback_events[1], Event::CloseRequested));
        let mut close = callback_events[1].clone();
        assert!(!close.is_handled());
        close.set_handled();
        assert!(!close.is_handled());
        assert!(!settings.defer_close(false).defer_close);
    }
}
