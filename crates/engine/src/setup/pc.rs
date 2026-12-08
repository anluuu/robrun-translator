//! "Seu PC aguenta?": the video cards (DXGI, any vendor), the NVIDIA driver (nvml.dll, which ships
//! with it), Vulkan (vulkan-1.dll, which ships with every current driver) and the free disk space.
//! Only reads; the verdict itself is pure.

use std::path::Path;

use serde::Serialize;

use super::manifest::GIB;
use crate::gpu::Gpu;

const MIN_DRIVER: u32 = 528;
/// whisper.cpp is built for 7.5, 8.6, 8.9 and 12.0.
const MIN_COMPUTE: (u32, u32) = (7, 5);
const SMALL_VRAM_MB: u64 = 6000;
const NOT_NVIDIA: &str = "Sua placa é {name}. Use o instalador AMD do tradutor.";
const NO_GPU: &str = "Não encontrei uma placa de vídeo.";
pub const NO_VULKAN: &str = "A placa não tem Vulkan: atualize o driver da placa de vídeo.";
const NVIDIA_ON_AMD_BUILD: &str = "Sua placa é NVIDIA: o instalador NVIDIA deixa a voz mais rápida.";
const INTEL_UNTESTED: &str = "Placas Intel não foram testadas.";
const NVIDIA_DRIVER_UNREADABLE: &str = "Não consegui ler o driver da NVIDIA: reinstale ou atualize o driver da placa de vídeo.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

impl Vendor {
    /// PCI vendor id, as DXGI reports it.
    pub fn from_id(id: u32) -> Vendor {
        match id {
            0x10DE => Vendor::Nvidia,
            0x1002 => Vendor::Amd,
            0x8086 => Vendor::Intel,
            _ => Vendor::Other,
        }
    }
}

/// A video card as DXGI lists it. `index` is its DXGI adapter index (DirectML's device id).
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub index: u32,
    pub name: String,
    pub vram_mb: u64,
    pub vendor: Vendor,
    /// Windows' software renderer (Microsoft Basic Render Driver): not a card.
    pub software: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GpuInfo {
    pub name: String,
    pub vram_mb: u64,
    pub compute: (u32, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NvidiaInfo {
    pub driver: String,
    pub gpus: Vec<GpuInfo>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Ok,
    Warn,
    Block,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub enum Link {
    NvidiaDrivers,
    AmdDrivers,
    /// The project's GitHub Releases, where both installers are.
    Releases,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CheckLine {
    pub level: Level,
    pub text: String,
    pub link: Option<Link>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PcReport {
    pub lines: Vec<CheckLine>,
    pub blocked: bool,
}

fn line(level: Level, text: String) -> CheckLine {
    CheckLine { level, text, link: None }
}

/// GiB, as Windows shows "GB".
fn gb_down(bytes: u64) -> u64 {
    bytes / GIB
}
fn gb_up(bytes: u64) -> u64 {
    bytes.div_ceil(GIB)
}

/// The card with the most memory, leaving out Windows' software renderer.
pub fn best_adapter(adapters: &[Adapter]) -> Option<&Adapter> {
    adapters.iter().filter(|a| !a.software).max_by_key(|a| a.vram_mb)
}

fn card_line(name: &str, vram_mb: u64) -> CheckLine {
    let gb = (vram_mb + 512) / 1024;
    if vram_mb < SMALL_VRAM_MB {
        line(Level::Warn, format!("Placa {name} · {gb} GB (o jogo pode ficar mais pesado)"))
    } else {
        line(Level::Ok, format!("Placa {name} · {gb} GB"))
    }
}

fn space_line(free: u64, required: u64) -> CheckLine {
    if required == 0 {
        line(Level::Ok, "Arquivos já baixados".into())
    } else if free >= required {
        line(Level::Ok, format!("Espaço livre: {} GB (precisa de {} GB)", gb_down(free), gb_up(required)))
    } else {
        line(
            Level::Block,
            format!("Espaço livre: {} GB. Libere mais {} GB para baixar os arquivos.", gb_down(free), gb_up(required - free)),
        )
    }
}

fn report(lines: Vec<CheckLine>) -> PcReport {
    let blocked = lines.iter().any(|l| l.level == Level::Block);
    PcReport { lines, blocked }
}

/// The verdict of the first screen for this build (`gpu`).
/// - `nvidia`: what nvml.dll reported (the AMD build passes an Err: it does not use it);
/// - `adapters`: the cards DXGI lists; `vulkan`: whether vulkan-1.dll loads;
/// - `required`: free space the missing downloads need (`manifest::required_free`; 0 = nothing to download).
pub fn check_pc(gpu: Gpu, nvidia: &Result<NvidiaInfo, String>, adapters: &[Adapter], vulkan: bool, free: u64, required: u64) -> PcReport {
    match gpu {
        Gpu::Nvidia => check_nvidia_build(nvidia, adapters, free, required),
        Gpu::Amd => check_amd_build(adapters, vulkan, free, required),
    }
}

fn check_nvidia_build(nvidia: &Result<NvidiaInfo, String>, adapters: &[Adapter], free: u64, required: u64) -> PcReport {
    let Ok(info) = nvidia else {
        // No NVIDIA driver: name the card that is there, and where its installer is.
        let only = match best_adapter(adapters) {
            // An NVIDIA card whose driver did not answer: the fix is the driver, not the other installer.
            Some(card) if card.vendor == Vendor::Nvidia => CheckLine {
                level: Level::Block,
                text: NVIDIA_DRIVER_UNREADABLE.into(),
                link: Some(Link::NvidiaDrivers),
            },
            Some(card) => CheckLine { level: Level::Block, text: NOT_NVIDIA.replace("{name}", &card.name), link: Some(Link::Releases) },
            None => line(Level::Block, NO_GPU.into()),
        };
        return report(vec![only]);
    };
    let mut lines = Vec::new();
    let usable = info.gpus.iter().filter(|g| g.compute >= MIN_COMPUTE).max_by_key(|g| g.vram_mb);
    match usable {
        Some(gpu) => lines.push(card_line(&gpu.name, gpu.vram_mb)),
        None => {
            let name = info.gpus.iter().max_by_key(|g| g.vram_mb).map(|g| g.name.as_str()).unwrap_or("NVIDIA");
            lines.push(line(
                Level::Block,
                format!("A placa {name} é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova."),
            ));
        }
    }
    let major: u32 = info.driver.split('.').next().and_then(|m| m.trim().parse().ok()).unwrap_or(0);
    lines.push(if major >= MIN_DRIVER {
        line(Level::Ok, format!("Driver {} (precisa de {MIN_DRIVER} ou mais novo)", info.driver))
    } else {
        CheckLine {
            level: Level::Block,
            text: format!("Driver {}: atualize o driver da NVIDIA (precisa do {MIN_DRIVER} ou mais novo).", info.driver),
            link: Some(Link::NvidiaDrivers),
        }
    });
    lines.push(space_line(free, required));
    report(lines)
}

fn check_amd_build(adapters: &[Adapter], vulkan: bool, free: u64, required: u64) -> PcReport {
    let Some(card) = best_adapter(adapters) else {
        return report(vec![line(Level::Block, NO_GPU.into())]);
    };
    let mut lines = vec![card_line(&card.name, card.vram_mb)];
    match card.vendor {
        Vendor::Nvidia => lines.push(CheckLine { level: Level::Warn, text: NVIDIA_ON_AMD_BUILD.into(), link: Some(Link::Releases) }),
        Vendor::Intel => lines.push(line(Level::Warn, INTEL_UNTESTED.into())),
        Vendor::Amd | Vendor::Other => {}
    }
    if !vulkan {
        let link = match card.vendor {
            Vendor::Nvidia => Some(Link::NvidiaDrivers),
            Vendor::Amd => Some(Link::AmdDrivers),
            Vendor::Intel | Vendor::Other => None,
        };
        lines.push(CheckLine { level: Level::Block, text: NO_VULKAN.into(), link });
    }
    lines.push(space_line(free, required));
    report(lines)
}

/// Every video card DXGI lists, in DXGI's order; empty if DXGI fails.
pub fn query_adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

    // SAFETY: plain COM calls on a factory this function owns; the description is a local copy.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Vec::new() };
        let mut list = Vec::new();
        // EnumAdapters1 fails with DXGI_ERROR_NOT_FOUND past the last card.
        for index in 0u32.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else { break };
            let Ok(desc) = adapter.GetDesc1() else { continue };
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            list.push(Adapter {
                index,
                name: String::from_utf16_lossy(&desc.Description[..len]).trim().to_string(),
                vram_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
                vendor: Vendor::from_id(desc.VendorId),
                software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
            });
        }
        list
    }
}

/// AMD build: whether Whisper can run on Vulkan here (the loader is installed and ggml finds a
/// GPU on it: an old driver's loader can lack a Vulkan 1.2 device).
pub fn vulkan_ready() -> bool {
    vulkan_present() && !crate::asr::whisper_gpu_devices().is_empty()
}

/// Whether the Vulkan loader (installed by the video driver) is on this PC.
pub fn vulkan_present() -> bool {
    // SAFETY: vulkan-1.dll is the Khronos loader; loading it runs no code of ours and it is dropped at once.
    unsafe { libloading::Library::new("vulkan-1.dll") }.is_ok()
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type Device = *mut std::ffi::c_void;

/// Card, memory and driver of every NVIDIA GPU. Err = no usable NVIDIA driver here.
pub fn query_nvidia() -> Result<NvidiaInfo, String> {
    use std::ffi::{CStr, c_char, c_int, c_uint};

    use libloading::{Library, Symbol};

    const NVSMI: &str = r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll";
    // SAFETY: nvml.dll is NVIDIA's management library; the symbols below have the signatures of
    // its public header (nvml.h), and every buffer passed is as large as the length given.
    unsafe {
        let lib = Library::new("nvml.dll")
            .or_else(|_| Library::new(NVSMI))
            .map_err(|e| format!("nvml.dll: {e}"))?;
        let sym = |name: &[u8]| -> Result<Symbol<'_, *const ()>, String> {
            lib.get(name).map_err(|e| format!("nvml {}: {e}", String::from_utf8_lossy(name)))
        };
        let init: Symbol<unsafe extern "C" fn() -> c_int> = std::mem::transmute(sym(b"nvmlInit_v2\0")?);
        let shutdown: Symbol<unsafe extern "C" fn() -> c_int> = std::mem::transmute(sym(b"nvmlShutdown\0")?);
        let driver_version: Symbol<unsafe extern "C" fn(*mut c_char, c_uint) -> c_int> =
            std::mem::transmute(sym(b"nvmlSystemGetDriverVersion\0")?);
        let count: Symbol<unsafe extern "C" fn(*mut c_uint) -> c_int> = std::mem::transmute(sym(b"nvmlDeviceGetCount_v2\0")?);
        let by_index: Symbol<unsafe extern "C" fn(c_uint, *mut Device) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetHandleByIndex_v2\0")?);
        let name: Symbol<unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetName\0")?);
        let memory: Symbol<unsafe extern "C" fn(Device, *mut NvmlMemory) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetMemoryInfo\0")?);
        let compute: Symbol<unsafe extern "C" fn(Device, *mut c_int, *mut c_int) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetCudaComputeCapability\0")?);

        if init() != 0 {
            return Err("nvmlInit falhou".into());
        }
        let result = (|| {
            let mut buf = [0 as c_char; 96];
            if driver_version(buf.as_mut_ptr(), buf.len() as c_uint) != 0 {
                return Err("versão do driver".to_string());
            }
            let driver = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
            let mut n: c_uint = 0;
            if count(&mut n) != 0 || n == 0 {
                return Err("nenhuma placa NVIDIA".to_string());
            }
            let mut gpus = Vec::new();
            for i in 0..n {
                let mut dev: Device = std::ptr::null_mut();
                if by_index(i, &mut dev) != 0 {
                    continue;
                }
                let mut buf = [0 as c_char; 96];
                let gpu_name = if name(dev, buf.as_mut_ptr(), buf.len() as c_uint) == 0 {
                    CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
                } else {
                    "NVIDIA".to_string()
                };
                let mut mem = NvmlMemory::default();
                let vram_mb = if memory(dev, &mut mem) == 0 { mem.total / (1024 * 1024) } else { 0 };
                let (mut major, mut minor) = (0, 0);
                let cc = if compute(dev, &mut major, &mut minor) == 0 { (major as u32, minor as u32) } else { (0, 0) };
                gpus.push(GpuInfo { name: gpu_name, vram_mb, compute: cc });
            }
            if gpus.is_empty() {
                return Err("nenhuma placa NVIDIA".to_string());
            }
            Ok(NvidiaInfo { driver, gpus })
        })();
        shutdown();
        result
    }
}

/// Bytes free for this user on the disk of `path` (or of its nearest existing parent); 0 if unknown.
pub fn free_space(path: &Path) -> u64 {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;

    let Some(existing) = path.ancestors().find(|p| p.exists()) else { return 0 };
    let mut avail = 0u64;
    // SAFETY: a valid path string and an out pointer to a local.
    match unsafe { GetDiskFreeSpaceExW(&HSTRING::from(existing.as_os_str()), Some(&mut avail), None, None) } {
        Ok(()) => avail,
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Gpu;

    fn rtx(name: &str, vram_mb: u64, compute: (u32, u32)) -> GpuInfo {
        GpuInfo { name: format!("NVIDIA GeForce {name}"), vram_mb, compute }
    }

    fn pc(driver: &str, gpus: Vec<GpuInfo>) -> Result<NvidiaInfo, String> {
        Ok(NvidiaInfo { driver: driver.into(), gpus })
    }

    fn adapter(index: u32, name: &str, vram_mb: u64, vendor: Vendor) -> Adapter {
        Adapter { index, name: name.into(), vram_mb, vendor, software: false }
    }

    fn software(index: u32) -> Adapter {
        Adapter { index, name: "Microsoft Basic Render Driver".into(), vram_mb: 0, vendor: Vendor::Other, software: true }
    }

    fn rx6600() -> Adapter {
        adapter(0, "AMD Radeon RX 6600", 8176, Vendor::Amd)
    }

    fn rtx_adapter() -> Vec<Adapter> {
        vec![adapter(0, "NVIDIA GeForce RTX 3060", 12288, Vendor::Nvidia)]
    }

    /// The NVIDIA build's check with nvml's answer and one NVIDIA adapter.
    fn nvidia_check(nvidia: &Result<NvidiaInfo, String>, free: u64, required: u64) -> PcReport {
        check_pc(Gpu::Nvidia, nvidia, &rtx_adapter(), true, free, required)
    }

    fn amd_check(adapters: &[Adapter], vulkan: bool) -> PcReport {
        check_pc(Gpu::Amd, &Err("sem nvml".into()), adapters, vulkan, FREE, NEED)
    }

    fn texts(r: &PcReport) -> Vec<&str> {
        r.lines.iter().map(|l| l.text.as_str()).collect()
    }

    fn find<'a>(r: &'a PcReport, text: &str) -> &'a CheckLine {
        r.lines.iter().find(|l| l.text == text).unwrap_or_else(|| panic!("{text:?} not in {:?}", texts(r)))
    }

    const FREE: u64 = 80 * GIB;
    const NEED: u64 = 6 * GIB;

    #[test]
    fn no_nvidia_blocks_with_the_amd_message() {
        let r = check_pc(Gpu::Nvidia, &Err("nvml.dll não encontrado".into()), &[rx6600()], true, FREE, NEED);
        assert_eq!(r.lines[0].text, NOT_NVIDIA.replace("{name}", "AMD Radeon RX 6600"));
        assert_eq!(r.lines[0].level, Level::Block);
        assert!(r.blocked);
    }

    #[test]
    fn nvidia_build_on_amd_points_to_the_amd_installer() {
        let r = check_pc(Gpu::Nvidia, &Err("nvml.dll não encontrado".into()), &[rx6600()], true, FREE, NEED);
        assert_eq!(
            r.lines,
            [CheckLine {
                level: Level::Block,
                text: "Sua placa é AMD Radeon RX 6600. Use o instalador AMD do tradutor.".into(),
                link: Some(Link::Releases),
            }]
        );
        assert!(r.blocked);
    }

    #[test]
    fn nvidia_card_without_a_readable_driver_asks_for_the_driver() {
        // nvml failed, but DXGI sees an NVIDIA card: the AMD installer is not the answer.
        let card = adapter(0, "NVIDIA GeForce RTX 3060", 12288, Vendor::Nvidia);
        let r = check_pc(Gpu::Nvidia, &Err("nvmlInit falhou".into()), &[card], true, FREE, NEED);
        assert_eq!(
            r.lines,
            [CheckLine { level: Level::Block, text: NVIDIA_DRIVER_UNREADABLE.into(), link: Some(Link::NvidiaDrivers) }]
        );
        assert!(r.blocked);
    }

    #[test]
    fn only_software_adapter_is_no_gpu() {
        for gpu in [Gpu::Nvidia, Gpu::Amd] {
            let r = check_pc(gpu, &Err("sem nvml".into()), &[software(0)], true, FREE, NEED);
            assert_eq!((r.lines[0].level, r.lines[0].text.as_str()), (Level::Block, "Não encontrei uma placa de vídeo."), "{gpu:?}");
            assert!(r.blocked, "{gpu:?}");
        }
    }

    #[test]
    fn amd_build_on_amd_passes() {
        let r = amd_check(&[rx6600()], true);
        assert_eq!((r.lines[0].level, r.lines[0].text.as_str()), (Level::Ok, "Placa AMD Radeon RX 6600 · 8 GB"));
        assert_eq!(texts(&r), ["Placa AMD Radeon RX 6600 · 8 GB", "Espaço livre: 80 GB (precisa de 6 GB)"]);
        assert!(!r.blocked);
    }

    #[test]
    fn amd_without_vulkan_blocks_with_driver_link() {
        let r = amd_check(&[rx6600()], false);
        let l = find(&r, NO_VULKAN);
        assert_eq!((l.level, l.link), (Level::Block, Some(Link::AmdDrivers)));
        assert!(r.blocked);
    }

    #[test]
    fn amd_build_on_nvidia_only_warns() {
        let r = amd_check(&[adapter(0, "NVIDIA GeForce RTX 4060", 8188, Vendor::Nvidia)], true);
        let l = find(&r, NVIDIA_ON_AMD_BUILD);
        assert_eq!((l.level, l.link), (Level::Warn, Some(Link::Releases)));
        assert!(!r.blocked);
    }

    #[test]
    fn amd_build_on_intel_warns_untested() {
        let r = amd_check(&[adapter(0, "Intel(R) Arc(TM) A750 Graphics", 8096, Vendor::Intel)], true);
        assert_eq!(find(&r, INTEL_UNTESTED).level, Level::Warn);
        assert!(!r.blocked);
    }

    #[test]
    fn amd_small_vram_only_warns() {
        let r = amd_check(&[adapter(0, "AMD Radeon RX 6500 XT", 4080, Vendor::Amd)], true);
        assert_eq!(
            (r.lines[0].level, r.lines[0].text.as_str()),
            (Level::Warn, "Placa AMD Radeon RX 6500 XT · 4 GB (o jogo pode ficar mais pesado)")
        );
        assert!(!r.blocked);
    }

    #[test]
    fn best_adapter_picks_most_vram_skipping_software() {
        let list = [adapter(0, "Intel(R) UHD Graphics", 128, Vendor::Intel), software(1), adapter(2, "AMD Radeon RX 6600", 8176, Vendor::Amd)];
        assert_eq!(best_adapter(&list).map(|a| a.index), Some(2));
        assert_eq!(best_adapter(&[software(0)]), None);
    }

    #[test]
    fn vendor_ids_map() {
        assert_eq!(Vendor::from_id(0x10DE), Vendor::Nvidia);
        assert_eq!(Vendor::from_id(0x1002), Vendor::Amd);
        assert_eq!(Vendor::from_id(0x8086), Vendor::Intel);
        assert_eq!(Vendor::from_id(0x1414), Vendor::Other);
    }

    #[test]
    fn healthy_pc_passes() {
        let r = nvidia_check(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED);
        assert_eq!(
            texts(&r),
            ["Placa NVIDIA GeForce RTX 3060 · 12 GB", "Driver 566.36 (precisa de 528 ou mais novo)", "Espaço livre: 80 GB (precisa de 6 GB)"]
        );
        assert!(r.lines.iter().all(|l| l.level == Level::Ok));
        assert!(!r.blocked);
    }

    #[test]
    fn old_driver_blocks() {
        let r = nvidia_check(&pc("527.56", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED);
        let line = &r.lines[1];
        assert_eq!(line.text, "Driver 527.56: atualize o driver da NVIDIA (precisa do 528 ou mais novo).");
        assert_eq!((line.level, line.link), (Level::Block, Some(Link::NvidiaDrivers)));
        assert!(r.blocked);
        assert!(!nvidia_check(&pc("528.02", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED).blocked);
    }

    #[test]
    fn pre_turing_card_blocks() {
        let r = nvidia_check(&pc("566.36", vec![rtx("GTX 1080", 8192, (6, 1))]), FREE, NEED);
        assert_eq!(
            (r.lines[0].level, r.lines[0].text.as_str()),
            (Level::Block, "A placa NVIDIA GeForce GTX 1080 é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova.")
        );
        assert!(r.blocked);
    }

    #[test]
    fn small_vram_only_warns() {
        let r = nvidia_check(&pc("566.36", vec![rtx("RTX 3050", 4096, (8, 6))]), FREE, NEED);
        assert_eq!(
            (r.lines[0].level, r.lines[0].text.as_str()),
            (Level::Warn, "Placa NVIDIA GeForce RTX 3050 · 4 GB (o jogo pode ficar mais pesado)")
        );
        assert!(!r.blocked);
    }

    #[test]
    fn low_disk_blocks_with_how_much_to_free() {
        let (free, need) = (GIB * 7 / 2, GIB * 27 / 5); // 3.5 GiB free, 5.4 GiB needed
        let r = nvidia_check(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), free, need);
        assert_eq!(
            (r.lines[2].level, r.lines[2].text.as_str()),
            (Level::Block, "Espaço livre: 3 GB. Libere mais 2 GB para baixar os arquivos.")
        );
        assert!(r.blocked);
    }

    #[test]
    fn nothing_to_download_needs_no_space() {
        let r = nvidia_check(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), GIB / 2, 0);
        assert_eq!((r.lines[2].level, r.lines[2].text.as_str()), (Level::Ok, "Arquivos já baixados"));
    }

    #[test]
    fn picks_the_best_card() {
        let r = nvidia_check(&pc("566.36", vec![rtx("GTX 1080", 8192, (6, 1)), rtx("RTX 2060", 6144, (7, 5))]), FREE, NEED);
        assert_eq!(r.lines[0].text, "Placa NVIDIA GeForce RTX 2060 · 6 GB");
        assert!(!r.blocked);
    }

    #[test]
    fn free_space_of_a_missing_folder_uses_its_parent() {
        let d = tempfile::tempdir().unwrap();
        assert!(free_space(&d.path().join("not/yet/here")) > 0);
    }

    #[test]
    #[ignore]
    fn nvml_sees_this_pc() {
        let info = query_nvidia().unwrap();
        println!("{info:?}");
        assert!(!info.gpus.is_empty());
    }

    #[test]
    #[ignore = "reads this PC's cards (the owner's RTX 4060)"]
    fn dxgi_sees_this_pc() {
        let adapters = query_adapters();
        println!("{adapters:?}");
        let best = best_adapter(&adapters).unwrap();
        assert_eq!(best.vendor, Vendor::Nvidia);
        assert!(best.vram_mb > 6000, "{best:?}");
        assert!(vulkan_present());
    }
}
