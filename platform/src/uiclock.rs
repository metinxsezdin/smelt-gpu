//! The GPU's clock, by reading alone: the kernel says it in a file. `SMELT_GPU_CLOCK=1`: one line a second in the log, of ten readings, so that a run shows at what clock our jobs were done.
//! Nothing here writes: the governor is the phone's.

/// The PowerVR's `devfreq` on the Pixel 10: 396 to 1,094 MHz, in Hz.
pub const FILE: &str = "/sys/class/devfreq/34f00000.gpu0/cur_freq";

fn mhz(text: &str) -> Option<u32> { Some((text.trim().parse::<u64>().ok()? / 1_000_000) as u32) }

/// The clock now, in MHz; none where the file cannot be read.
pub fn now() -> Option<u32> { read().ok() }

fn read() -> Result<u32, String> {
    let text = std::fs::read_to_string(FILE).map_err(|e| e.to_string())?;
    mhz(&text).ok_or_else(|| format!("it says {text:?}"))
}

fn line(mut seen: Vec<u32>) -> String {
    seen.sort();
    match seen[..] {
        [] => "no reading".into(),
        [least, .., most] => format!("{least} to {most} MHz, median {} ({} readings in a second)", seen[seen.len() / 2], seen.len()),
        [one] => format!("{one} MHz (1 reading)"),
    }
}

/// `SMELT_GPU_CLOCK=1`: a line a second for as long as the process lives. Where the app may not read the file it says so once and is over.
pub fn report() {
    if !std::env::var("SMELT_GPU_CLOCK").is_ok_and(|v| v == "1") { return }
    let run = || loop {
        let mut seen = Vec::new();
        for _ in 0..10 {
            match read() {
                Ok(c) => seen.push(c),
                Err(e) => return eprintln!("smelt-hybrid: gpu clock: {FILE} cannot be read: {e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        eprintln!("smelt-hybrid: gpu clock: {}", line(seen));
    };
    if let Err(e) = std::thread::Builder::new().name("smelt-clock".into()).spawn(run) { eprintln!("smelt-hybrid: gpu clock: no thread: {e}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_line_says_the_least_the_most_and_the_middle() {
        assert_eq!([mhz("396000000\n"), mhz("1094000000"), mhz(""), mhz("x")], [Some(396), Some(1094), None, None]);
        assert_eq!(line(vec![1094, 396, 396, 500]), "396 to 1094 MHz, median 500 (4 readings in a second)");
        assert_eq!((line(vec![]), line(vec![396])), ("no reading".into(), "396 MHz (1 reading)".into()));
    }
}
