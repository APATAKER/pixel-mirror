#[cfg(windows)]
pub fn capture_window_png(hwnd_raw: isize) -> anyhow::Result<Vec<u8>> {
    use anyhow::{bail, Context};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP,
        HDC, HGDIOBJ, SRCCOPY,
    };
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsIconic, PW_RENDERFULLCONTENT,
    };

    struct DcGuard(HWND, HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.1.is_null() {
                unsafe {
                    ReleaseDC(self.0, self.1);
                }
            }
        }
    }

    struct MemDcGuard(HDC);
    impl Drop for MemDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }

    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0 as HGDIOBJ);
                }
            }
        }
    }

    let hwnd: HWND = hwnd_raw as HWND;
    if hwnd.is_null() {
        bail!("invalid null desktop window handle");
    }

    unsafe {
        if IsIconic(hwnd) != 0 {
            bail!("cannot capture Pixel Mirror window while minimized");
        }

        let mut rect: RECT = zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return Err(std::io::Error::last_os_error()).context("GetWindowRect failed");
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            bail!("invalid desktop window dimensions ({width}x{height})");
        }

        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err(std::io::Error::last_os_error()).context("GetDC(NULL) failed");
        }
        let _screen_guard = DcGuard(std::ptr::null_mut(), screen_dc);

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            return Err(std::io::Error::last_os_error()).context("CreateCompatibleDC failed");
        }
        let _mem_guard = MemDcGuard(mem_dc);

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..zeroed()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(
            screen_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            std::ptr::null_mut(),
            0,
        );
        if hbmp.is_null() || bits_ptr.is_null() {
            return Err(std::io::Error::last_os_error()).context("CreateDIBSection failed");
        }
        let _bmp_guard = BitmapGuard(hbmp);

        let prev_obj = SelectObject(mem_dc, hbmp as HGDIOBJ);
        let printed = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT);
        if printed == 0 {
            let win_dc = GetDC(hwnd);
            if win_dc.is_null() {
                SelectObject(mem_dc, prev_obj);
                bail!("PrintWindow failed and GetDC(hwnd) returned null");
            }
            let _win_guard = DcGuard(hwnd, win_dc);
            let blt_ok = BitBlt(
                mem_dc,
                0,
                0,
                width,
                height,
                win_dc,
                0,
                0,
                SRCCOPY | CAPTUREBLT,
            );
            if blt_ok == 0 {
                SelectObject(mem_dc, prev_obj);
                return Err(std::io::Error::last_os_error()).context("BitBlt fallback failed");
            }
        }
        SelectObject(mem_dc, prev_obj);

        let pixel_count = (width as usize) * (height as usize);
        let bgra = std::slice::from_raw_parts(bits_ptr as *const u8, pixel_count * 4);
        let mut rgba = vec![0u8; pixel_count * 4];
        for (src, dst) in bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }

        let mut png_buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_buf, width as u32, height as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&rgba)?;
        }
        Ok(png_buf)
    }
}

#[cfg(not(windows))]
pub fn capture_window_png(_hwnd_raw: isize) -> anyhow::Result<Vec<u8>> {
    anyhow::bail!("desktop window screenshot is only implemented on Windows")
}
