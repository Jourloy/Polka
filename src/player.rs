//! Pictures and video for the preview. Pictures are decoded by WIC, video and sound by Media
//! Foundation on the graphics card; both hand GPUI plain BGRA images.

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::GENERIC_READ,
        Foundation::{E_FAIL, HMODULE, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11Texture2D,
            },
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource,
                IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
                WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
                WICBitmapTransformFlipHorizontal, WICBitmapTransformFlipVertical,
                WICBitmapTransformOptions, WICBitmapTransformRotate0, WICBitmapTransformRotate90,
                WICBitmapTransformRotate180, WICBitmapTransformRotate270,
                WICDecodeMetadataCacheOnDemand,
            },
        },
        Media::MediaFoundation::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            StructuredStorage::PropVariantToUInt16WithDefault,
        },
    },
    core::{BSTR, HSTRING, Interface, Result, implement, w},
};

fn render_image(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    // The buffer type says RGBA, but GPUI reads it as BGRA.
    let buffer = RgbaImage::from_raw(width, height, bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buffer)])))
}

fn fit(width: u32, height: u32, max: (u32, u32)) -> (u32, u32) {
    let scale = (max.0 as f64 / width as f64)
        .min(max.1 as f64 / height as f64)
        .min(1.);
    let side = |n: u32| ((n as f64 * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// Decodes a picture, turned the way the camera was held and no larger than `max` on a side.
pub fn load_picture(path: &Path, max: u32) -> Result<(Arc<RenderImage>, (u32, u32))> {
    unsafe {
        // Already initialised on this thread in another mode is fine too.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;

        // Scaling comes first: the JPEG decoder can then skip most of its work.
        let (w1, h1) = fit(width, height, (max, max));
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w1, h1, WICBitmapInterpolationModeFant)?;
        let mut source: IWICBitmapSource = scaler.cast()?;

        let orientation = frame
            .GetMetadataQueryReader()
            .and_then(|reader| {
                let mut value = Default::default();
                reader.GetMetadataByName(w!("System.Photo.Orientation"), &mut value)?;
                Ok(PropVariantToUInt16WithDefault(&value, 1))
            })
            .unwrap_or(1);
        let turn = orientation_transform(orientation);
        if turn != WICBitmapTransformRotate0 {
            // Turning reads pixels out of order, which a streaming decoder does very slowly.
            let cached = factory.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
            let rotator = factory.CreateBitmapFlipRotator()?;
            rotator.Initialize(&cached, turn)?;
            source = rotator.cast()?;
        }
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &source,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0, 0);
        converter.GetSize(&mut w, &mut h)?;
        let mut pixels = vec![0; (w * h * 4) as usize];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        let original = if orientation >= 5 {
            (height, width)
        } else {
            (width, height)
        };
        let image = render_image(w, h, pixels).ok_or(E_FAIL)?;
        Ok((image, original))
    }
}

/// EXIF orientation, values 1 to 8.
fn orientation_transform(orientation: u16) -> WICBitmapTransformOptions {
    let flip = |turn: WICBitmapTransformOptions, flip: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(turn.0 | flip.0)
    };
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => flip(
            WICBitmapTransformRotate270,
            WICBitmapTransformFlipHorizontal,
        ),
        6 => WICBitmapTransformRotate90,
        7 => flip(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

enum Command {
    Toggle,
    Seek(f64),
}

#[derive(Default)]
pub struct Playback {
    frame: Mutex<Option<Arc<RenderImage>>>,
    time: AtomicU64,
    duration: AtomicU64,
    paused: AtomicBool,
    failed: AtomicBool,
}

/// Plays a video or a sound file until dropped.
pub struct Player {
    commands: Sender<Command>,
    pub state: Arc<Playback>,
}

impl Player {
    pub fn open(path: PathBuf) -> Self {
        let (commands, inbox) = channel();
        let state = Arc::new(Playback::default());
        let shared = state.clone();
        std::thread::spawn(move || {
            if play(&path, inbox, &shared).is_err() {
                shared.failed.store(true, Relaxed);
            }
        });
        Self { commands, state }
    }

    pub fn toggle(&self) {
        let _ = self.commands.send(Command::Toggle);
    }

    pub fn seek(&self, seconds: f64) {
        let _ = self.commands.send(Command::Seek(seconds));
    }
}

impl Playback {
    pub fn take_frame(&self) -> Option<Arc<RenderImage>> {
        self.frame.lock().unwrap().take()
    }
    pub fn time(&self) -> f64 {
        f64::from_bits(self.time.load(Relaxed))
    }
    pub fn duration(&self) -> f64 {
        f64::from_bits(self.duration.load(Relaxed))
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Relaxed)
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Relaxed)
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<AtomicBool>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.0.store(true, Relaxed);
        }
        Ok(())
    }
}

fn play(path: &Path, inbox: Receiver<Command>, state: &Playback) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;

        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (device, context): (ID3D11Device, ID3D11DeviceContext) =
            (device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?);
        let _ = device
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.ok_or(E_FAIL)?;
        manager.ResetDevice(&device, token)?;

        let failed = Arc::new(AtomicBool::new(false));
        let notify: IMFMediaEngineNotify = Notify(failed.clone()).into();
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 3)?;
        let attributes = attributes.ok_or(E_FAIL)?;
        attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
        attributes.SetUINT32(
            &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
            DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
        )?;
        let factory: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
        let engine: IMFMediaEngineEx = factory.CreateInstance(0, &attributes)?.cast()?;
        engine.SetAutoPlay(true)?;
        // A byte stream instead of a URL: a "#" or "%" in the name would break the URL.
        let name = HSTRING::from(path);
        let stream = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            &name,
        )?;
        engine.SetSourceFromByteStream(&stream, &BSTR::from_wide(&name))?;

        let result = present(&engine, &device, &context, &inbox, &failed, state);
        engine.Shutdown()?;
        result
    }
}

unsafe fn present(
    engine: &IMFMediaEngineEx,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    inbox: &Receiver<Command>,
    failed: &AtomicBool,
    state: &Playback,
) -> Result<()> {
    const HAVE_METADATA: u16 = 1;
    let mut surface: Option<(ID3D11Texture2D, ID3D11Texture2D, u32, u32)> = None;
    let mut shown = i64::MIN;
    loop {
        match inbox.recv_timeout(Duration::from_millis(4)) {
            Ok(Command::Toggle) => unsafe {
                if engine.IsPaused().as_bool() || engine.IsEnded().as_bool() {
                    engine.Play()?;
                } else {
                    engine.Pause()?;
                }
            },
            Ok(Command::Seek(seconds)) => unsafe { engine.SetCurrentTime(seconds)? },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if failed.load(Relaxed) {
            return Err(E_FAIL.into());
        }
        unsafe {
            if engine.GetReadyState() < HAVE_METADATA {
                continue;
            }
            state.time.store(engine.GetCurrentTime().to_bits(), Relaxed);
            state
                .duration
                .store(engine.GetDuration().to_bits(), Relaxed);
            state.paused.store(
                (engine.IsPaused().as_bool()) || engine.IsEnded().as_bool(),
                Relaxed,
            );
            if !engine.HasVideo().as_bool() {
                continue;
            }
            // Succeeds without a new frame too, then the time stamp stays the same.
            let Ok(stamp) = engine.OnVideoStreamTick() else {
                continue;
            };
            if stamp == shown {
                continue;
            }
            if surface.is_none() {
                let (mut width, mut height) = (0, 0);
                engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
                let (width, height) = fit(width.max(1), height.max(1), (1600, 1000));
                surface = Some((
                    texture(device, width, height, false)?,
                    texture(device, width, height, true)?,
                    width,
                    height,
                ));
            }
            let Some((target, staging, width, height)) = &surface else {
                continue;
            };
            let area = RECT {
                left: 0,
                top: 0,
                right: *width as i32,
                bottom: *height as i32,
            };
            if engine
                .TransferVideoFrame(target, None, &area, None)
                .is_err()
            {
                continue;
            }
            context.CopyResource(staging, target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let row = *width as usize * 4;
            let mut pixels = Vec::with_capacity(row * *height as usize);
            for y in 0..*height as usize {
                let line = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(line, row));
            }
            context.Unmap(staging, 0);
            // The decoder leaves the alpha channel empty.
            pixels
                .iter_mut()
                .skip(3)
                .step_by(4)
                .for_each(|alpha| *alpha = 255);
            *state.frame.lock().unwrap() = render_image(*width, *height, pixels);
            shown = stamp;
        }
    }
}

fn texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    staging: bool,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if staging {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if staging {
            0
        } else {
            D3D11_BIND_RENDER_TARGET.0 as u32
        },
        CPUAccessFlags: if staging {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    Ok(texture.ok_or(E_FAIL)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_a_photo_the_way_the_camera_was_held() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/rotated.jpg");
        let (image, size) = load_picture(Path::new(file), 1000).unwrap();
        assert_eq!(size, (32, 64));
        // Stored with red (BGR 0, 0, 255) on top; turned clockwise, red is on the right.
        let row = &image.as_bytes(0).unwrap()[32 * 4 * 32..][..32 * 4];
        assert!(row[0] > 200 && row[2] < 50, "left: {:?}", &row[..4]);
        assert!(
            row[31 * 4] < 50 && row[31 * 4 + 2] > 200,
            "right: {:?}",
            &row[31 * 4..]
        );
    }

    #[test]
    fn fits_without_enlarging() {
        assert_eq!(fit(4000, 2000, (1000, 1000)), (1000, 500));
        assert_eq!(fit(100, 50, (1000, 1000)), (100, 50));
        assert_eq!(fit(1080, 1920, (1600, 1000)), (563, 1000));
    }
}
