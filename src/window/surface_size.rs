/// Fit a physical window size into the device's 2D texture limit without cropping.
///
/// Both axes shrink by the same factor, rounded to the nearest nonzero pixel.
/// Callers can skip reconfiguration for minimized windows instead of using the
/// nonzero fallback needed when creating a surface.
pub fn fit_surface_size(width: u32, height: u32, max_dimension: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let longest = width.max(height);
    let limit = max_dimension.max(1);
    if longest <= limit {
        return (width, height);
    }

    let longest = u64::from(longest);
    let scale = |axis| {
        let rounded = (u64::from(axis) * u64::from(limit) + longest / 2) / longest;
        // The quotient cannot exceed `limit`, and a very narrow axis rounds to 0.
        u32::try_from(rounded.max(1)).unwrap_or(limit)
    };
    (scale(width), scale(height))
}

#[cfg(test)]
mod tests {
    use super::fit_surface_size;

    #[test]
    fn fits_either_oversized_axis_without_cropping() {
        assert_eq!(fit_surface_size(12000, 6000, 8192), (8192, 4096));
        assert_eq!(fit_surface_size(6000, 12000, 8192), (4096, 8192));
        assert_eq!(fit_surface_size(16384, 12288, 8192), (8192, 6144));
    }

    #[test]
    fn keeps_sizes_at_and_below_the_device_limit() {
        assert_eq!(fit_surface_size(8191, 8192, 8192), (8191, 8192));
        assert_eq!(fit_surface_size(8192, 8192, 8192), (8192, 8192));
        assert_eq!(fit_surface_size(8193, 1024, 8192), (8192, 1024));
        assert_eq!(fit_surface_size(8192, 4096, 4096), (4096, 2048));
    }

    #[test]
    fn never_produces_a_zero_extent() {
        assert_eq!(fit_surface_size(0, 0, 8192), (1, 1));
        assert_eq!(fit_surface_size(0, 768, 8192), (1, 768));
        assert_eq!(fit_surface_size(768, 0, 8192), (768, 1));
        assert_eq!(fit_surface_size(1, u32::MAX, 8192), (1, 8192));
        assert_eq!(fit_surface_size(u32::MAX, u32::MAX, 8192), (8192, 8192));
    }
}
