//! Saves a drawing to a PNG file.

use std::path::Path;

use windows::{
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
            GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
            WICBitmapPaletteTypeCustom,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{HSTRING, Result},
};

use crate::canvas::Surface;

/// Writes the file.
pub fn save(surface: &Surface, path: &Path) -> Result<()> {
    let (width, height) = (surface.width.unsigned_abs(), surface.height.unsigned_abs());
    // SAFETY: all buffers and texts live until the calls return.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let format = &GUID_WICPixelFormat32bppPBGRA;
        let bitmap = factory.CreateBitmapFromMemory(width, height, format, width * 4, surface.pixels())?;
        let converter = factory.CreateFormatConverter()?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        converter.Initialize(
            &bitmap,
            &raw const format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&raw mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        frame.SetPixelFormat(&raw mut format)?;
        frame.WriteSource(&converter, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}
