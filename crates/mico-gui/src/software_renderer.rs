//! Windows WARP can occupy nearly every guest processor between meter updates.
//! Restrict only software rendering, leaving hardware-accelerated desktops alone.

use std::sync::Mutex;
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetProcessAffinityMask, SetPriorityClass,
    SetProcessAffinityMask,
};

static MASKS: Mutex<Option<(usize, usize)>> = Mutex::new(None);

fn current_mask() -> Option<usize> {
    let (mut mask, mut system) = (0, 0);
    // SAFETY: the pseudo-handle is ours and both outputs are live.
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) }.ok()?;
    Some(mask)
}

pub fn limit() {
    let mut masks = MASKS.lock().unwrap();
    // SAFETY: only change this GUI process.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    let Some(original) = current_mask().filter(|m| m.count_ones() >= 4) else {
        return;
    };
    // Respect existing affinity restrictions. Pick two allowed processors
    // spread across the mask to avoid adjacent SMT siblings.
    let limited = (original & original.wrapping_neg()) | (1 << original.ilog2());
    // SAFETY: limited is a nonempty subset of this process's current mask.
    if unsafe { SetProcessAffinityMask(GetCurrentProcess(), limited) }.is_ok() {
        *masks = Some((original, limited));
    }
}

/// Children inherit affinity at creation. Temporarily lift our own cap for
/// micod (and its audio workers), including when the GUI turns Mico back on.
pub fn spawn_daemon(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let masks = MASKS.lock().unwrap();
    let Some((original, limited)) = *masks else {
        return cmd.spawn();
    };
    if current_mask() != Some(limited) {
        return cmd.spawn();
    }
    // SAFETY: restore this process's previous masks around CreateProcess.
    let restored = unsafe { SetProcessAffinityMask(GetCurrentProcess(), original) }.is_ok();
    let child = cmd.spawn();
    if restored {
        // SAFETY: the same process and mask used by limit().
        let _ = unsafe { SetProcessAffinityMask(GetCurrentProcess(), limited) };
    }
    child
}
