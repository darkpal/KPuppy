//! Where the program was when a fatal signal came, for the journal's last
//! line: the library, the address in it, who called and what was touched
//! ("fatal signal 11 in libGLESv2.so.2 at 0x1a2b from kpuppy-native at
//! 0x3c4d touching 0x0"). `addr2line` finds the line of the program by such
//! an address (native/README.md).
//!
//! All of it runs in the signal handler: nothing here allocates, locks or
//! calls more of libc than open, read, close and clock_gettime.

use std::sync::atomic::{AtomicU64, Ordering};

/// The monotonic clock when the app started, ms.
static STARTED: AtomicU64 = AtomicU64::new(0);

fn clock() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000
}

/// For the time of a crash: called as the app starts.
pub fn started() {
    STARTED.store(clock(), Ordering::Relaxed);
}

/// The system writes down no memory of the app when it crashes. The TV would
/// keep it in the app's folder for ever, 130 MB at a time, with the tokens of
/// the session in it (22 Dec 2026).
pub fn no_core_files() {
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

/// Those that builds up to 0.5.0 have left in the app's folder.
pub fn remove_core_files(dir: &std::path::Path) -> usize {
    let is_core = |name: &str| {
        name.strip_prefix("core").is_some_and(|n| {
            n.is_empty() || n.strip_prefix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter(|f| f.file_name().to_str().is_some_and(is_core) && f.file_type().is_ok_and(|t| t.is_file()))
        .filter(|f| std::fs::remove_file(f.path()).is_ok())
        .count()
}

/// A line put together without the heap; what does not fit is left out.
pub struct Line {
    bytes: [u8; 240],
    len: usize,
}

impl Line {
    pub fn text(&mut self, text: &[u8]) {
        for &b in text {
            if self.len < self.bytes.len() {
                self.bytes[self.len] = b;
                self.len += 1;
            }
        }
    }

    fn number(&mut self, mut n: usize, base: usize) {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b"0123456789abcdef"[n % base];
            n /= base;
            if n == 0 || at == 0 {
                break;
            }
        }
        self.text(&digits[at..]);
    }

    fn address(&mut self, n: usize) {
        self.text(b"0x");
        self.number(n, 16);
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// An address by the file whose code is there, if it is a file's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    name: [u8; 48],
    len: usize,
    at: usize,
}

impl Place {
    fn told(&self, line: &mut Line, how: &[u8]) {
        line.text(how);
        if self.len > 0 {
            line.text(&self.name[..self.len]);
            line.text(b" at ");
        }
        line.address(self.at);
    }
}

/// /proc/self/maps, taken byte by byte: "<start>-<end> <rights> <offset>
/// <device> <inode>  <path>".
struct Maps {
    places: [Place; 2],
    known: [bool; 2],
    field: u8,
    start: usize,
    end: usize,
    inode: usize,
    /// The last part of the path.
    name: [u8; 48],
    len: usize,
    /// The file of the line before, and where its first piece is.
    file: usize,
    base: usize,
}

impl Maps {
    fn new(addresses: [usize; 2]) -> Maps {
        Maps {
            places: addresses.map(|at| Place { name: [0; 48], len: 0, at }),
            known: [false; 2],
            field: 0,
            start: 0,
            end: 0,
            inode: 0,
            name: [0; 48],
            len: 0,
            file: 0,
            base: 0,
        }
    }

    fn take(&mut self, b: u8) {
        let digit = (b as char).to_digit(16).map_or(0, |d| d as usize);
        match (self.field, b) {
            (_, b'\n') => self.line(),
            (0, b'-') => self.field = 1,
            (1..=4, b' ') => self.field += 1,
            (5, b' ') if self.inode > 0 => self.field = 6,
            (5, b' ') => {}
            (0, _) => self.start = (self.start << 4) | digit,
            (1, _) => self.end = (self.end << 4) | digit,
            (5, b'0'..=b'9') => self.inode = self.inode.wrapping_mul(10).wrapping_add(digit),
            // "[heap]": no file.
            (5, _) => self.field = 7,
            (6, b'/') => self.len = 0,
            (6, _) if self.len < self.name.len() && (b != b' ' || self.len > 0) => {
                self.name[self.len] = b;
                self.len += 1;
            }
            _ => {}
        }
    }

    fn line(&mut self) {
        if self.inode > 0 {
            if self.inode != self.file {
                (self.file, self.base) = (self.inode, self.start);
            }
            for (place, known) in self.places.iter_mut().zip(&mut self.known) {
                if !*known && (self.start..self.end).contains(&place.at) {
                    *known = true;
                    (place.name, place.len) = (self.name, self.len);
                    place.at -= self.base;
                }
            }
        }
        (self.field, self.start, self.end, self.inode, self.len) = (0, 0, 0, 0, 0);
    }
}

fn places(addresses: [usize; 2]) -> [Place; 2] {
    let mut maps = Maps::new(addresses);
    let fd = unsafe { libc::open(c"/proc/self/maps".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd >= 0 {
        let mut piece = [0u8; 512];
        loop {
            let n = unsafe { libc::read(fd, piece.as_mut_ptr().cast(), piece.len()) };
            if n <= 0 {
                break;
            }
            piece[..n as usize].iter().for_each(|&b| maps.take(b));
        }
        unsafe { libc::close(fd) };
    }
    maps.places
}

/// The instruction that was running and the one after the last call, if the
/// processor keeps it at hand.
fn registers(context: *mut libc::c_void) -> [usize; 2] {
    if context.is_null() {
        return [0, 0];
    }
    let at = unsafe { &(*context.cast::<libc::ucontext_t>()).uc_mcontext };
    #[cfg(target_arch = "arm")]
    // The last bit of the second tells Thumb code.
    return [at.arm_pc as usize, at.arm_lr as usize & !1];
    #[cfg(target_arch = "x86_64")]
    return [at.gregs[libc::REG_RIP as usize] as usize, 0];
    #[cfg(not(any(target_arch = "arm", target_arch = "x86_64")))]
    {
        let _ = at;
        [0, 0]
    }
}

/// The journal's line of a fatal signal.
pub fn line(signal: libc::c_int, info: *mut libc::siginfo_t, context: *mut libc::c_void) -> Line {
    let mut line = Line { bytes: [0; 240], len: 0 };
    let now = clock().saturating_sub(STARTED.load(Ordering::Relaxed)) as usize;
    line.number(now / 1000, 10);
    line.text(&[b'.', b'0' + (now / 100 % 10) as u8, b'0' + (now / 10 % 10) as u8, b'0' + (now % 10) as u8]);
    line.text(b" fatal signal ");
    line.number(signal.unsigned_abs() as usize, 10);
    let [here, caller] = registers(context);
    let [here, caller] = places([here, caller]);
    here.told(&mut line, b" in ");
    if caller.at != 0 {
        caller.told(&mut line, b" from ");
    }
    // Only these two know it, and not when another program has sent them.
    if !info.is_null() && matches!(signal, libc::SIGSEGV | libc::SIGBUS) && unsafe { (*info).si_code } > 0 {
        line.text(b" touching ");
        line.address(unsafe { (*info).si_addr() } as usize);
    }
    line.text(b"\n");
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_told_by_its_file() {
        let text = "\
00010000-00410000 r-xp 00000000 b3:22 131090     /media/developer/apps/usr/palm/applications/com.kpuppy.native/kpuppy-native
00420000-00440000 r--p 00400000 b3:22 131090     /media/developer/apps/usr/palm/applications/com.kpuppy.native/kpuppy-native
01a00000-01c00000 rw-p 00000000 00:00 0          [heap]
b6000000-b6010000 r-xp 00000000 b3:0a 77         /usr/lib/libmali one.so.0
b6010000-b6020000 ---p 00010000 b3:0a 77         /usr/lib/libmali one.so.0
b6020000-b6030000 r-xp 00020000 b3:0a 77         /usr/lib/libmali one.so.0
b6f00000-b6f01000 r-xp 00000000 00:00 0          [sigpage]
";
        let told = |here: usize, caller: usize| {
            let mut maps = Maps::new([here, caller]);
            text.bytes().for_each(|b| maps.take(b));
            let mut line = Line { bytes: [0; 240], len: 0 };
            maps.places[0].told(&mut line, b"in ");
            maps.places[1].told(&mut line, b" from ");
            String::from_utf8(line.bytes().to_vec()).unwrap()
        };
        assert_eq!(told(0xb602_1234, 0x0042_0010), "in libmali one.so.0 at 0x21234 from kpuppy-native at 0x410010");
        // No file's: a call of nothing, the heap.
        assert_eq!(told(0, 0x01a0_0000), "in 0x0 from 0x1a00000");
    }

    #[test]
    fn what_a_crash_left_is_removed_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("kpuppy-core-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("core.7")).unwrap();
        for name in ["core", "core.28310", "core.", "core.log", "core.12a", "score.1", "home.json"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        assert_eq!(remove_core_files(&dir), 2);
        assert!(!dir.join("core").exists() && !dir.join("core.28310").exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 6);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_line_never_grows_past_its_room() {
        let mut line = Line { bytes: [0; 240], len: 0 };
        (0..50).for_each(|_| line.text(b"kpuppy"));
        assert_eq!(line.bytes().len(), 240);
        let mut line = Line { bytes: [0; 240], len: 0 };
        line.number(0, 10);
        line.address(usize::MAX);
        assert!(line.bytes().starts_with(b"00xffffffff"));
    }

    #[test]
    fn this_very_program_is_found() {
        let here = this_very_program_is_found as *const () as usize;
        let [place, _] = places([here, 0]);
        let name = std::str::from_utf8(&place.name[..place.len]).unwrap();
        let program = std::env::current_exe().unwrap();
        assert!(program.file_name().unwrap().to_str().unwrap().starts_with(name), "{name}");
        assert!(place.at > 0 && place.at < here);
        // The whole line of a signal without anything known but the time.
        // A machine that has just been switched on may not run for long yet.
        let ago = clock().min(62_045);
        STARTED.store(clock() - ago, Ordering::Relaxed);
        let line = line(6, std::ptr::null_mut(), std::ptr::null_mut());
        let text = std::str::from_utf8(line.bytes()).unwrap();
        let (time, rest) = text.split_once(' ').unwrap();
        assert_eq!(rest, "fatal signal 6 in 0x0\n");
        let past = time.parse::<f64>().unwrap() - ago as f64 / 1000.0;
        assert!((-0.002..1.0).contains(&past), "{time}");
    }
}
