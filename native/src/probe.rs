//! Platform facts for the stage 0 screen. Everything here is read-only
//! except the storage probe, which writes one small marker file per
//! candidate directory to learn where the app may keep data and whether it
//! survives an app update.
//!
//! Identifying data (serial numbers, MAC addresses, device IDs) is never
//! read: the owner photographs this screen.

use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const MARKER_FILE: &str = ".kpuppy-native-probe";

pub fn read_small(path: &str) -> Option<String> {
    use std::io::Read;
    let mut file = fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    file.by_ref().take(64 * 1024).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[derive(Debug, Default, PartialEq)]
pub struct CpuInfo {
    pub cores: usize,
    pub part: Option<String>,
    pub features: Option<String>,
    pub hardware: Option<String>,
}

pub fn parse_cpuinfo(text: &str) -> CpuInfo {
    let mut info = CpuInfo::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "processor" => info.cores += 1,
            "CPU part" if info.part.is_none() => info.part = Some(value.to_owned()),
            "Features" if info.features.is_none() => info.features = Some(value.to_owned()),
            "Hardware" if info.hardware.is_none() => info.hardware = Some(value.to_owned()),
            _ => {}
        }
    }
    info
}

pub fn cpu_part_name(part: &str) -> Option<&'static str> {
    Some(match part.to_ascii_lowercase().as_str() {
        "0xc07" => "Cortex-A7",
        "0xc08" => "Cortex-A8",
        "0xc09" => "Cortex-A9",
        "0xc0d" => "Cortex-A12",
        "0xc0e" => "Cortex-A17",
        "0xc0f" => "Cortex-A15",
        "0xd03" => "Cortex-A53",
        "0xd04" => "Cortex-A35",
        "0xd05" => "Cortex-A55",
        "0xd07" => "Cortex-A57",
        "0xd08" => "Cortex-A72",
        "0xd09" => "Cortex-A73",
        "0xd0a" => "Cortex-A75",
        "0xd0b" => "Cortex-A76",
        _ => return None,
    })
}

impl CpuInfo {
    pub fn has_feature(&self, name: &str) -> bool {
        self.features.as_deref().is_some_and(|f| f.split_whitespace().any(|x| x == name))
    }

    /// Cores, core type and the floating-point and SIMD features: from
    /// `hwcap` (AT_HWCAP of a 32-bit ARM process) when given, otherwise from
    /// the Features line.
    pub fn summary(&self, hwcap: Option<u64>) -> String {
        let part = match self.part.as_deref() {
            Some(p) => cpu_part_name(p).map_or_else(|| format!("part {p}"), |n| n.to_owned()),
            None => "unknown core".to_owned(),
        };
        let yes_no = |b: bool| if b { "yes" } else { "no" };
        let flags: Vec<String> = match hwcap {
            Some(bits) => ARM_HWCAP
                .iter()
                .map(|&(name, bit)| format!("{name} {}", yes_no(bits & (1 << bit) != 0)))
                .chain(std::iter::once("(AT_HWCAP)".to_owned()))
                .collect(),
            None => ARM_HWCAP.iter().map(|&(f, _)| format!("{f} {}", yes_no(self.has_feature(f)))).collect(),
        };
        format!("{} × {part} · {}", self.cores.max(1), flags.join(" · "))
    }
}

/// Feature names as in /proc/cpuinfo of 32-bit ARM kernels, and their bits
/// in AT_HWCAP (linux/arch/arm/include/uapi/asm/hwcap.h).
const ARM_HWCAP: [(&str, u32); 5] = [("neon", 12), ("vfpv3", 13), ("vfpv4", 16), ("vfpd32", 19), ("idiva", 17)];

/// AT_HWCAP of this process, from /proc/self/auxv.
pub fn auxv_hwcap() -> Option<u64> {
    parse_auxv_hwcap(&std::fs::read("/proc/self/auxv").ok()?, std::mem::size_of::<usize>())
}

fn parse_auxv_hwcap(data: &[u8], word: usize) -> Option<u64> {
    const AT_NULL: u64 = 0;
    const AT_HWCAP: u64 = 16;
    let read = |bytes: &[u8]| bytes.iter().rev().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    for pair in data.chunks_exact(word * 2) {
        let (key, value) = (read(&pair[..word]), read(&pair[word..]));
        match key {
            AT_HWCAP => return Some(value),
            AT_NULL => break,
            _ => {}
        }
    }
    None
}

#[derive(Debug, Default, PartialEq)]
pub struct MemInfo {
    pub total_kb: u64,
    pub available_kb: Option<u64>,
}

pub fn parse_meminfo(text: &str) -> MemInfo {
    let mut info = MemInfo::default();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(key), Some(value)) = (parts.next(), parts.next()) else { continue };
        let Ok(value) = value.parse::<u64>() else { continue };
        match key {
            "MemTotal:" => info.total_kb = value,
            "MemAvailable:" => info.available_kb = Some(value),
            _ => {}
        }
    }
    info
}

/// Value of a string field in flat JSON such as nyx's os_info.json.
pub fn json_str(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            c => out.push(c),
        }
    }
    None
}

/// webOS release from nyx (`webos_release`, codename, build id), falling
/// back to /etc/starfish-release.
pub fn webos_release() -> Option<String> {
    if let Some(text) = read_small("/var/run/nyx/os_info.json") {
        let release = json_str(&text, "webos_release");
        let codename = json_str(&text, "webos_release_codename");
        let build = json_str(&text, "webos_build_id");
        if release.is_some() || codename.is_some() {
            let mut s = format!("webOS {}", release.unwrap_or_else(|| "?".into()));
            if let Some(c) = codename {
                s.push_str(&format!(" ({c})"));
            }
            if let Some(b) = build {
                s.push_str(&format!(" build {b}"));
            }
            return Some(s);
        }
    }
    read_small("/etc/starfish-release").and_then(|t| starfish_release(&t))
}

/// "Rockhopper release 4.10.2-31 (goldilocks2-gorongosa)", in the words of
/// [`webos_release`].
fn starfish_release(text: &str) -> Option<String> {
    let rest = text.lines().find_map(|l| l.split_once("release "))?.1.trim();
    let version = rest.split([' ', '-']).next()?;
    let codename = rest.split_once(' ').map_or("", |(_, c)| c);
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| format!("webOS {version} {codename}").trim_end().to_owned())
}

/// Whether the TV has a 4K screen, once it has said so.
static UHD: OnceLock<bool> = OnceLock::new();

/// A 4K TV, unless it has said that it is not.
pub fn shows_4k() -> bool {
    UHD.get().copied().unwrap_or(true)
}

/// The TV's model and firmware, as it tells any app ("OLED55GX3LA",
/// "04.40.10"); nothing of this very TV. It also says whether it is 4K.
pub fn tv_model() -> Option<(String, String)> {
    let ask = |keys: &str| {
        let uri = "luna://com.webos.service.tv.systemproperty/getSystemInfo";
        let out = crate::bus::ask(uri, keys, Duration::from_secs(3)).ok()?;
        json_str(&out, "modelName").filter(|m| !m.is_empty()).map(|model| (model, out))
    };
    // A firmware that does not know the last key may refuse them all.
    let (model, out) = ask(r#"{"keys":["modelName","firmwareVersion","UHD"]}"#)
        .or_else(|| ask(r#"{"keys":["modelName","firmwareVersion"]}"#))?;
    if let Some(uhd) = says_uhd(&out) {
        let _ = UHD.set(uhd);
    }
    Some((model, json_str(&out, "firmwareVersion").unwrap_or_default()))
}

fn says_uhd(answer: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(answer.trim()).ok()?;
    let uhd = &v["UHD"];
    uhd.as_bool().or_else(|| uhd.as_str()?.to_ascii_lowercase().parse().ok())
}

pub fn device_tree_model() -> Option<String> {
    let text = read_small("/proc/device-tree/model")?;
    let model = text.trim_matches(char::from(0)).trim().to_owned();
    (!model.is_empty()).then_some(model)
}

pub fn uname() -> String {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut u) } != 0 {
        return "uname failed".into();
    }
    let field = |f: &[libc::c_char]| unsafe { CStr::from_ptr(f.as_ptr()) }.to_string_lossy().into_owned();
    format!("{} {} {}", field(&u.sysname), field(&u.release), field(&u.machine))
}

pub fn glibc_version() -> String {
    unsafe { CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy().into_owned()
}

pub fn ids() -> String {
    let (uid, euid, gid) = unsafe { (libc::getuid(), libc::geteuid(), libc::getgid()) };
    format!("uid {uid} euid {euid} gid {gid}")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub version: String,
    pub written_unix: u64,
}

pub fn parse_marker(text: &str) -> Option<Marker> {
    let mut parts = text.split_whitespace();
    if parts.next()? != "kpuppy-native" {
        return None;
    }
    let version = parts.next()?.to_owned();
    let written_unix = parts.next()?.parse().ok()?;
    Some(Marker { version, written_unix })
}

#[derive(Clone, Debug, PartialEq)]
pub enum StorageOutcome {
    Missing,
    NotWritable(String),
    Writable { previous: Option<Marker> },
}

#[derive(Clone, Debug)]
pub struct StorageResult {
    pub label: String,
    pub path: PathBuf,
    pub outcome: StorageOutcome,
}

/// Reads a marker left by an earlier run (possibly an earlier version), then
/// writes a fresh one.
pub fn probe_dir(label: &str, path: &Path, version: &str, now_unix: u64) -> StorageResult {
    let outcome = if !path.is_dir() {
        StorageOutcome::Missing
    } else {
        let marker = path.join(MARKER_FILE);
        let previous = fs::read_to_string(&marker).ok().and_then(|t| parse_marker(&t));
        match fs::write(&marker, format!("kpuppy-native {version} {now_unix}\n")) {
            Ok(()) => StorageOutcome::Writable { previous },
            Err(e) => StorageOutcome::NotWritable(short_io_error(&e)),
        }
    };
    StorageResult { label: label.to_owned(), path: path.to_path_buf(), outcome }
}

fn short_io_error(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::EROFS) => "read-only fs".into(),
        Some(libc::EACCES) => "permission denied".into(),
        Some(libc::EPERM) => "not permitted".into(),
        Some(libc::ENOSPC) => "no space".into(),
        _ => e.to_string(),
    }
}

impl StorageResult {
    pub fn describe(&self, now_unix: u64) -> String {
        let state = match &self.outcome {
            StorageOutcome::Missing => "no such dir".to_owned(),
            StorageOutcome::NotWritable(e) => format!("not writable ({e})"),
            StorageOutcome::Writable { previous: None } => "writable · first run here".to_owned(),
            StorageOutcome::Writable { previous: Some(m) } => {
                format!("writable · kept marker of v{} from {}", m.version, ago(now_unix, m.written_unix))
            }
        };
        format!("{}: {} — {state}", self.label, self.path.display())
    }
}

pub fn ago(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..=89 => format!("{s} s ago"),
        90..=5399 => format!("{} min ago", (s + 30) / 60),
        5400..=172_799 => format!("{} h ago", (s + 1800) / 3600),
        _ => format!("{} days ago", (s + 43_200) / 86_400),
    }
}

/// Which of `names` (file name prefixes) exist in the library directories.
pub fn libraries_present(dirs: &[&str], names: &[(&'static str, &str)]) -> Vec<(&'static str, bool)> {
    let mut files = Vec::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            files.extend(entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
        }
    }
    names.iter().map(|&(label, prefix)| (label, files.iter().any(|f| f.starts_with(prefix)))).collect()
}

/// Font files under `root` (up to three levels deep): count and a few names.
pub fn system_fonts(root: &Path) -> (usize, Vec<String>) {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, depth + 1, out);
                }
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
                && matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc")
            {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    let mut names = Vec::new();
    walk(root, 0, &mut names);
    names.sort();
    (names.len(), names.into_iter().take(4).collect())
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPUINFO: &str = "processor\t: 0\nmodel name\t: ARMv7 Processor rev 4 (v7l)\nBogoMIPS\t: 48.00\n\
Features\t: half thumb fastmult vfp edsp neon vfpv3 tls vfpv4 idiva idivt vfpd32 lpae evtstrm\n\
CPU implementer\t: 0x41\nCPU part\t: 0xd03\n\nprocessor\t: 1\nFeatures\t: half thumb\nCPU part\t: 0xd03\n\n\
Hardware\t: LG Electronics DTV SoC\n";

    #[test]
    fn reads_hwcap_from_auxv() {
        // 32-bit auxv: (AT_PAGESZ, 4096), (AT_HWCAP, bits), (AT_NULL, 0).
        let words: [u32; 6] = [6, 4096, 16, 0x0037_b0d7, 0, 0];
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(parse_auxv_hwcap(&bytes, 4), Some(0x0037_b0d7));
        assert_eq!(parse_auxv_hwcap(&bytes[..8], 4), None);
        let words64: [u64; 4] = [16, 0x1234, 0, 0];
        let bytes64: Vec<u8> = words64.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(parse_auxv_hwcap(&bytes64, 8), Some(0x1234));
    }

    #[test]
    fn parses_cpuinfo() {
        let info = parse_cpuinfo(CPUINFO);
        assert_eq!(info.cores, 2);
        assert_eq!(info.part.as_deref(), Some("0xd03"));
        assert!(info.has_feature("neon") && info.has_feature("vfpd32"));
        assert!(!info.has_feature("aes"));
        assert_eq!(info.hardware.as_deref(), Some("LG Electronics DTV SoC"));
        assert_eq!(info.summary(None), "2 × Cortex-A53 · neon yes · vfpv3 yes · vfpv4 yes · vfpd32 yes · idiva yes");
        // Cortex-A55 on a 64-bit kernel: arm64 names in cpuinfo, the truth in AT_HWCAP.
        let a55 = parse_cpuinfo("processor : 0\nFeatures : fp asimd evtstrm aes\nCPU part : 0xd05\n");
        let hwcap = (1 << 12) | (1 << 13) | (1 << 16) | (1 << 19) | (1 << 17);
        assert_eq!(
            a55.summary(Some(hwcap)),
            "1 × Cortex-A55 · neon yes · vfpv3 yes · vfpv4 yes · vfpd32 yes · idiva yes · (AT_HWCAP)"
        );
        assert_eq!(a55.summary(Some(1 << 12)).matches(" no").count(), 4);
        assert_eq!(
            parse_cpuinfo("").summary(None),
            "1 × unknown core · neon no · vfpv3 no · vfpv4 no · vfpd32 no · idiva no"
        );
    }

    #[test]
    fn parses_meminfo() {
        let m = parse_meminfo("MemTotal:        1504052 kB\nMemFree:  10 kB\nMemAvailable:     612000 kB\n");
        assert_eq!(m, MemInfo { total_kb: 1_504_052, available_kb: Some(612_000) });
        assert_eq!(parse_meminfo("MemTotal: 5 kB").available_kb, None);
    }

    #[test]
    fn the_older_file_tells_the_release_too() {
        let of = |t| starfish_release(t);
        assert_eq!(of("Rockhopper release 4.10.2-31 (goldilocks2-x)\n").unwrap(), "webOS 4.10.2 (goldilocks2-x)");
        assert_eq!(of("Rockhopper release 3.4.0").unwrap(), "webOS 3.4.0");
        assert_eq!(of("release notes"), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn extracts_flat_json_strings() {
        let json = r#"{ "webos_release": "6.3.1", "webos_release_codename" : "kisscurl-kongsfjorden", "x": "a\"b" }"#;
        assert_eq!(json_str(json, "webos_release").as_deref(), Some("6.3.1"));
        assert_eq!(says_uhd(r#"{"modelName":"43LK5900PLA","UHD":"false","returnValue":true}"#), Some(false));
        assert_eq!(says_uhd(r#"{"UHD":"true"}"#), Some(true));
        assert_eq!(says_uhd(r#"{"returnValue":false}"#), None);
        assert!(shows_4k(), "until it says otherwise");
        assert_eq!(json_str(json, "webos_release_codename").as_deref(), Some("kisscurl-kongsfjorden"));
        assert_eq!(json_str(json, "x").as_deref(), Some("a\"b"));
        assert_eq!(json_str(json, "missing"), None);
        assert_eq!(json_str(r#"{"n": 5}"#, "n"), None);
    }

    #[test]
    fn storage_probe_finds_marker_from_previous_run() {
        let dir = std::env::temp_dir().join(format!("kpuppy-probe-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let _ = fs::remove_file(dir.join(MARKER_FILE));
        let first = probe_dir("tmp", &dir, "0.1.0", 1000);
        assert_eq!(first.outcome, StorageOutcome::Writable { previous: None });
        let second = probe_dir("tmp", &dir, "0.2.0", 1600);
        assert_eq!(
            second.outcome,
            StorageOutcome::Writable { previous: Some(Marker { version: "0.1.0".into(), written_unix: 1000 }) }
        );
        assert!(second.describe(1600).ends_with("writable · kept marker of v0.1.0 from 10 min ago"));
        let missing = probe_dir("none", &dir.join("nope"), "0.1.0", 1);
        assert_eq!(missing.outcome, StorageOutcome::Missing);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markers_and_ages() {
        assert_eq!(
            parse_marker("kpuppy-native 0.1.0 1766200000\n"),
            Some(Marker { version: "0.1.0".into(), written_unix: 1_766_200_000 })
        );
        assert_eq!(parse_marker("garbage"), None);
        assert_eq!(ago(100, 40), "60 s ago");
        assert_eq!(ago(10_000, 0), "3 h ago");
        assert_eq!(ago(400_000, 0), "5 days ago");
    }

    #[test]
    fn finds_libraries_by_prefix() {
        let dir = std::env::temp_dir().join(format!("kpuppy-libs-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("libSDL2-2.0.so.0"), b"").unwrap();
        let d = dir.to_string_lossy().into_owned();
        let found =
            libraries_present(&[&d, "/nonexistent"], &[("SDL2", "libSDL2-2.0.so"), ("NDL", "libNDL_directmedia.so")]);
        assert_eq!(found, vec![("SDL2", true), ("NDL", false)]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
