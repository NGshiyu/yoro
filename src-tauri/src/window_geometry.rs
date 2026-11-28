use tauri::{LogicalUnit, PhysicalSize, PhysicalUnit, WebviewWindow, WindowSizeConstraints};

const DEFAULT_OUTER: PhysicalSize<u32> = PhysicalSize::new(2490, 1840);
const MAX_OUTER_WIDTH: u32 = 2530;

fn content_size(target: PhysicalSize<u32>, frame: PhysicalSize<u32>) -> PhysicalSize<u32> {
    PhysicalSize::new(
        target.width.saturating_sub(frame.width).max(1),
        target.height.saturating_sub(frame.height).max(1),
    )
}

pub fn initialize(window: &WebviewWindow) -> tauri::Result<()> {
    let outer = window.outer_size()?;
    let inner = window.inner_size()?;
    let frame = PhysicalSize::new(
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    // Screenshot dimensions include the title bar; set_size only sizes the content.
    let mut target = DEFAULT_OUTER;
    if let Some(monitor) = window.current_monitor()? {
        target.width = target.width.min(monitor.work_area().size.width);
        target.height = target.height.min(monitor.work_area().size.height);
    }
    let content = content_size(target, frame);
    let scale = window.scale_factor()?;
    window.set_size_constraints(WindowSizeConstraints {
        min_width: Some(LogicalUnit(640.0_f64.min(content.width as f64 / scale)).into()),
        min_height: Some(LogicalUnit(520.0_f64.min(content.height as f64 / scale)).into()),
        max_width: Some(PhysicalUnit(MAX_OUTER_WIDTH.saturating_sub(frame.width)).into()),
        max_height: None,
    })?;
    window.set_size(content)?;
    window.center()?;
    window.show()?;
    Ok(())
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("window_geometry_tests.rs");
}
