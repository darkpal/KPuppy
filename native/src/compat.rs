//! Compatibility with the glibc 2.12 sysroot used for webOS builds.
//!
//! Rust's std calls `getauxval` (glibc 2.16+) to size the signal stack. The
//! sysroot's libc lacks it, so the executable carries this replacement, which
//! reads /proc/self/auxv. It is not exported from the executable (the
//! sysroot's libc does not define the symbol), so the TV's own libraries keep
//! using their libc's version; scripts/check-elf.py verifies that.

#[cfg(all(target_arch = "arm", target_os = "linux", target_env = "gnu"))]
#[unsafe(no_mangle)]
pub extern "C" fn getauxval(kind: libc::c_ulong) -> libc::c_ulong {
    let mut buf = [0u8; 2048];
    let fd = unsafe { libc::open(c"/proc/self/auxv".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return 0;
    }
    let mut len = 0usize;
    while len < buf.len() {
        let n = unsafe { libc::read(fd, buf[len..].as_mut_ptr().cast(), buf.len() - len) };
        if n <= 0 {
            break;
        }
        len += n as usize;
    }
    unsafe { libc::close(fd) };
    let word = std::mem::size_of::<libc::c_ulong>();
    for pair in buf[..len].chunks_exact(word * 2) {
        let mut key = [0u8; std::mem::size_of::<libc::c_ulong>()];
        let mut val = [0u8; std::mem::size_of::<libc::c_ulong>()];
        key.copy_from_slice(&pair[..word]);
        val.copy_from_slice(&pair[word..]);
        let (key, val) = (libc::c_ulong::from_ne_bytes(key), libc::c_ulong::from_ne_bytes(val));
        if key == kind {
            return val;
        }
        if key == 0 {
            break;
        }
    }
    0
}
