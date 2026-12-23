//! Our own buffers on the phone's screen instead of the swapchain's (`SMELT_RING=1`, with `SMELT_SCREEN=1`; replace mode): step R1 of
//! VULKAN-FREE-PLAN.md section 6.
//!
//! gpu-host knows its pictures as `AImage`s of a reader (iDroid `gpu/host/display_out.hpp`): it acquires one, sends its buffer's handle to the app, and
//! deletes it when the app lets go, with the app's release fence. hybrid-lib answers those calls. When a frame of Vulkan's comes, Smelt draws the frame
//! into a buffer of this ring, Vulkan's image goes back to its swapchain at once, and gpu-host gets a handle of ours in its place.
//!
//! This is the table of the buffers, without a platform call, so all of it is tested on the Mac. The rules:
//! - Ring and swapchain together never have more buffers than the app keeps ([`APP_BUFFERS`]).
//! - Nothing here waits. No buffer free, or none whose release fence has signalled: the frame is Vulkan's.
//! - A buffer is drawn into only after its release came and that release's fence signalled.
//! - One wrong thing turns the ring off for the session: a fault while drawing (that buffer is never used again), a buffer of another layout, a release of
//!   something that is not out, a fence later than [`RELEASE_MS`]. What is out then is still answered.
//! - Buffers that are out when their reader is deleted are given up, not used again: the app may still show them, under their old ids.

use std::sync::Mutex;

/// gpu-host's comment names 5 to 6 pictures out at once at 120 Hz.
pub const SLOTS: usize = 6;
/// The app keeps this many buffers by id until the link ends, and throws out one that may be in use for one more (`app/jni/display.c`, `kBuffers`). The
/// swapchain's come first; how many it has is the driver's to say, so they are counted ([`Ring::seen`]) and the ring takes what is left.
pub const APP_BUFFERS: usize = 16;
/// Frames without a new buffer of the window's before the ring makes its first: by then the swapchain has shown all it has.
const SETTLED: u32 = 60;
/// Handles go round, so a late call with an old one is known as such.
const HANDLES: usize = 64;
/// The longest a release fence may take.
pub const RELEASE_MS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    /// Pixels a row.
    pub stride: u32,
    pub format: u32,
}

/// A buffer of the ring: the platform's object, its id and its dma-buf (the object's own, valid as long as it lives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub object: usize,
    pub id: u64,
    pub fd: i32,
    pub shape: Shape,
}

/// The platform's side.
pub trait Media: Send + Sync {
    fn make(&self, width: u32, height: u32) -> Result<Made, String>;
    fn unmake(&self, made: Made);
    /// Whether the fence has signalled by now. Does not wait.
    fn signalled(&self, fence: i32) -> bool;
    fn close(&self, fence: i32);
    fn now_ms(&self) -> u64;
}

/// What became of a frame drawn into a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Yes,
    /// Nothing was sent to the GPU, or it has ended.
    No,
    /// The GPU may still write into the buffer.
    Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// `fence`: -1 for none. `since`: when it was released; `turn`: in which order.
    Free { fence: i32, since: u64, turn: u64 },
    Drawing,
    Out { reader: usize, handle: usize },
    Lost,
}

#[derive(Default)]
struct Table {
    slots: Vec<(Made, State)>,
    next: usize,
    turn: u64,
    off: Option<String>,
    shown: u64,
    none_free: u64,
    most_out: usize,
    /// The window's own buffers, by id, and the frames since the last new one.
    window: Vec<u64>,
    settled: u32,
    /// Buffers of ours the app may know: all made since the link began, those given up too.
    made: usize,
}

pub struct Ring<M: Media> {
    media: M,
    /// Their addresses are the handles gpu-host gets as images.
    handles: Box<[u8; HANDLES]>,
    table: Mutex<Table>,
}

impl<M: Media> Ring<M> {
    pub fn new(media: M) -> Ring<M> {
        Ring { media, handles: Box::new([0; HANDLES]), table: Mutex::default() }
    }
    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn index(&self, image: usize) -> Option<usize> {
        image.checked_sub(self.handles.as_ptr() as usize).filter(|i| *i < HANDLES)
    }
    /// Whether `image` is a handle of this ring, out or not. The platform must never see one.
    pub fn ours(&self, image: usize) -> bool {
        self.index(image).is_some()
    }
    /// Why the ring is off, if it is.
    pub fn off(&self) -> Option<String> {
        self.table().off.clone()
    }

    /// A frame of the window's came in buffer `id`. To be called for every one, from the first on.
    pub fn seen(&self, id: u64) {
        let mut t = self.table();
        if t.window.contains(&id) {
            t.settled = t.settled.saturating_add(1);
        } else {
            t.window.push(id);
            t.settled = 0;
        }
    }

    /// Vulkan's frame `image` of `reader`, whose buffer is `like`. `draw` draws the frame into a buffer of ours; where it did, `give_back` gets Vulkan's
    /// image with what is left of its fence, and `image` and `fence` become ours. Else both stay as they are.
    pub fn swap(&self, reader: usize, image: &mut usize, fence: &mut i32, like: Shape, draw: impl FnOnce(&Made, &mut i32) -> Drawn, give_back: impl FnOnce(usize, i32)) -> bool {
        let Some(made) = self.take(like) else { return false };
        // A panic in `draw` leaves the buffer as being drawn, so unused.
        let drawn = draw(&made, fence);
        let mut t = self.table();
        let Some(i) = t.slots.iter().position(|s| s.0 == made && s.1 == State::Drawing) else { return false };
        match drawn {
            Drawn::Yes => {}
            Drawn::No => {
                // Free at once, and before those the app gave back.
                t.slots[i].1 = State::Free { fence: -1, since: 0, turn: 0 };
                return false;
            }
            Drawn::Fault => {
                t.slots[i].1 = State::Lost;
                t.turn_off("a fault while drawing");
                return false;
            }
        }
        let base = self.handles.as_ptr() as usize;
        let handle = (0..HANDLES).map(|k| base + (t.next + k) % HANDLES).find(|h| !t.slots.iter().any(|s| matches!(s.1, State::Out { handle, .. } if handle == *h)));
        let Some(handle) = handle else { return false };
        t.next = handle - base + 1;
        t.slots[i].1 = State::Out { reader, handle };
        t.shown += 1;
        let out = t.slots.iter().filter(|s| matches!(s.1, State::Out { .. })).count();
        t.most_out = t.most_out.max(out);
        if t.shown <= 3 || t.shown % 100 == 0 {
            eprintln!("smelt-hybrid: ring: {} frames from our own buffers, {} without a free one; {} buffers beside the window's {}, {out} out, at most {}",
                t.shown, t.none_free, t.slots.len(), t.window.len(), t.most_out);
        }
        drop(t);
        give_back(std::mem::replace(image, handle), std::mem::replace(fence, -1));
        true
    }

    /// A buffer to draw into, or none.
    fn take(&self, like: Shape) -> Option<Made> {
        let mut t = self.table();
        if t.off.is_some() {
            return None;
        }
        // Of another size (the window was made again): their time is over once they are back.
        while let Some(i) = t.slots.iter().position(|(m, s)| matches!(s, State::Free { .. }) && (m.shape.width, m.shape.height) != (like.width, like.height)) {
            self.drop_slot(&mut t, i);
        }
        let mut free: Vec<(u64, usize)> = t.slots.iter().enumerate().filter_map(|(i, s)| match s.1 { State::Free { turn, .. } => Some((turn, i)), _ => None }).collect();
        free.sort();
        for (_, i) in &free {
            let State::Free { fence, .. } = t.slots[*i].1 else { continue };
            if fence < 0 || self.media.signalled(fence) {
                if fence >= 0 {
                    self.media.close(fence);
                }
                t.slots[*i].1 = State::Drawing;
                return Some(t.slots[*i].0);
            }
        }
        let now = self.media.now_ms();
        if free.iter().any(|(_, i)| matches!(t.slots[*i].1, State::Free { since, .. } if now.saturating_sub(since) > RELEASE_MS)) {
            t.turn_off("a release fence did not come");
            return None;
        }
        if t.settled < SETTLED {
            return None;
        }
        if t.slots.len() == SLOTS || t.window.len() + t.made >= APP_BUFFERS {
            t.none_free += 1;
            if t.slots.is_empty() {
                let why = format!("no room in the app beside {} buffers of the window's and {} given up", t.window.len(), t.made);
                t.turn_off(&why);
            }
            return None;
        }
        match self.media.make(like.width, like.height) {
            Ok(m) if m.shape == like => {
                t.made += 1;
                t.slots.push((m, State::Drawing));
                Some(m)
            }
            Ok(m) => {
                self.media.unmake(m);
                t.turn_off(&format!("our buffer is {:?}, the window's {like:?}", m.shape));
                None
            }
            Err(e) => {
                t.turn_off(&format!("no buffer: {e}"));
                None
            }
        }
    }

    fn drop_slot(&self, t: &mut Table, i: usize) {
        let (made, state) = t.slots.remove(i);
        if let State::Free { fence, .. } = state
            && fence >= 0
        {
            self.media.close(fence);
        }
        self.media.unmake(made);
    }

    /// The platform's buffer behind a handle that is out.
    pub fn buffer(&self, image: usize) -> Option<usize> {
        self.table().slots.iter().find(|s| matches!(s.1, State::Out { handle, .. } if handle == image)).map(|s| s.0.object)
    }

    /// gpu-host lets go of `image`, whose buffer is off the screen once `fence` signals (-1: it is). False: not ours, the platform's call is to be made.
    pub fn release(&self, image: usize, fence: i32) -> bool {
        if !self.ours(image) {
            return false;
        }
        let since = self.media.now_ms();
        let mut t = self.table();
        t.turn += 1;
        let turn = t.turn;
        match t.slots.iter_mut().find(|s| matches!(s.1, State::Out { handle, .. } if handle == image)) {
            Some(s) => s.1 = State::Free { fence, since, turn },
            None => {
                if fence >= 0 {
                    self.media.close(fence);
                }
                t.turn_off("a release of a buffer that is not out");
            }
        }
        true
    }

    /// `reader` is about to be deleted, and with it, for gpu-host, every image it still has. gpu-host does that only after the link was lost, and at its end the
    /// app forgets all buffers: the count begins again.
    pub fn reader_gone(&self, reader: usize) {
        let mut t = self.table();
        while let Some(i) = t.slots.iter().position(|s| matches!(s.1, State::Out { reader: r, .. } if r == reader)) {
            self.drop_slot(&mut t, i);
        }
        t.window.clear();
        (t.settled, t.made) = (0, t.slots.len());
    }
}

impl Table {
    fn turn_off(&mut self, why: &str) {
        if self.off.is_none() {
            eprintln!("smelt-hybrid: ring: off for the session: {why}");
            self.off = Some(why.into());
        }
    }
}

/// `SMELT_RING=1`, which means nothing without `SMELT_SCREEN=1`.
pub fn wanted() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| asked(std::env::var("SMELT_RING").ok().as_deref(), crate::screen::wanted()))
}
fn asked(ring: Option<&str>, screen: bool) -> bool {
    screen && ring == Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const LIKE: Shape = Shape { width: 780, height: 1740, stride: 800, format: 1 };

    #[derive(Default)]
    struct World {
        made: Vec<Made>,
        gone: Vec<usize>,
        /// Fences that have not signalled.
        pending: Vec<i32>,
        closed: Vec<i32>,
        now: u64,
        stride: u32,
    }
    #[derive(Clone)]
    struct Fake(Arc<Mutex<World>>);
    impl Media for Fake {
        fn make(&self, width: u32, height: u32) -> Result<Made, String> {
            let mut w = self.0.lock().unwrap();
            let n = w.made.len() + 1;
            let m = Made { object: 0x1000 * n, id: n as u64, fd: 100 + n as i32, shape: Shape { width, height, stride: w.stride, format: 1 } };
            w.made.push(m);
            Ok(m)
        }
        fn unmake(&self, made: Made) {
            self.0.lock().unwrap().gone.push(made.object);
        }
        fn signalled(&self, fence: i32) -> bool {
            !self.0.lock().unwrap().pending.contains(&fence)
        }
        fn close(&self, fence: i32) {
            self.0.lock().unwrap().closed.push(fence);
        }
        fn now_ms(&self) -> u64 {
            self.0.lock().unwrap().now
        }
    }
    fn ring() -> (Ring<Fake>, Fake) {
        let f = Fake(Arc::new(Mutex::new(World { stride: 800, ..Default::default() })));
        let r = Ring::new(f.clone());
        settle(&r, 10);
        (r, f)
    }
    /// The window's frames before ours: `n` buffers in turn.
    fn settle(r: &Ring<Fake>, n: u64) {
        (0..n + SETTLED as u64).for_each(|i| r.seen(0x5000 + i % n));
    }
    const READER: usize = 7;
    /// Vulkan's image `image` comes; our handle where the frame was ours, with what went back.
    fn frame_as(r: &Ring<Fake>, image: usize, like: Shape, drawn: Drawn) -> Option<(usize, u64)> {
        let (mut i, mut f, mut back, mut id) = (image, 50, None, 0);
        let ok = r.swap(READER, &mut i, &mut f, like, |m, fence| { id = m.id; if drawn == Drawn::Yes { *fence = -1 } drawn }, |a, b| back = Some((a, b)));
        assert_eq!((ok, back), (ok, ok.then_some((image, -1))));
        if !ok { assert_eq!((i, f), (image, 50), "Vulkan's frame as it came") }
        ok.then(|| { assert!(f == -1 && r.ours(i) && !r.ours(image)); (i, id) })
    }
    fn frame(r: &Ring<Fake>) -> Option<(usize, u64)> {
        frame_as(r, 0x9_0000, LIKE, Drawn::Yes)
    }

    /// Thousands of frames with two on the screen: three buffers, each used again only after it came back, the longest away first.
    #[test]
    fn frames_go_round() {
        let (r, f) = ring();
        let mut out = std::collections::VecDeque::new();
        for n in 0..1000 {
            let (h, id) = frame(&r).unwrap();
            assert!(!out.iter().any(|o: &(usize, u64)| o.1 == id || o.0 == h), "frame {n}: a buffer that is out");
            assert_eq!(r.buffer(h), Some(0x1000 * id as usize));
            out.push_back((h, id));
            if out.len() == 3 {
                let (h, _) = out.pop_front().unwrap();
                assert!(r.release(h, -1));
                assert_eq!(r.buffer(h), None);
            }
        }
        assert_eq!((f.0.lock().unwrap().made.len(), r.off()), (3, None));
    }

    #[test]
    fn a_full_ring_leaves_the_frame_to_vulkan() {
        let (r, f) = ring();
        let out: Vec<_> = (0..SLOTS).map(|_| frame(&r).unwrap()).collect();
        assert_eq!((frame(&r), frame(&r), r.off()), (None, None, None));
        // Released out of order: the one that came back first is taken first.
        assert!(r.release(out[4].0, -1) && r.release(out[1].0, -1));
        assert_eq!((frame(&r).unwrap().1, frame(&r).unwrap().1), (out[4].1, out[1].1));
        assert_eq!(f.0.lock().unwrap().made.len(), SLOTS);
    }

    /// A buffer whose release fence has not signalled is not drawn into; another is. One that never signals ends the ring.
    #[test]
    fn a_release_fence_is_respected() {
        let (r, f) = ring();
        let out: Vec<_> = (0..SLOTS).map(|_| frame(&r).unwrap()).collect();
        f.0.lock().unwrap().pending = vec![60];
        assert!(r.release(out[0].0, 60) && r.release(out[1].0, 61));
        assert_eq!(frame(&r).unwrap().1, out[1].1);
        assert_eq!((frame(&r), f.0.lock().unwrap().closed.clone()), (None, vec![61]));
        f.0.lock().unwrap().now = RELEASE_MS;
        assert_eq!((frame(&r), r.off()), (None, None));
        f.0.lock().unwrap().pending.clear();
        assert_eq!(frame(&r).unwrap().1, out[0].1, "late, but in time");
        f.0.lock().unwrap().pending = vec![62];
        assert!(r.release(out[2].0, 62));
        f.0.lock().unwrap().now += RELEASE_MS + 1;
        assert_eq!(frame(&r), None);
        assert!(r.off().unwrap().contains("release fence"));
        // What is out is still answered.
        assert!(r.buffer(out[3].0).is_some() && r.release(out[3].0, -1));
    }

    #[test]
    fn a_wrong_release_turns_it_off() {
        let (r, f) = ring();
        assert!(!r.release(0x9_0000, 5), "the platform's image is the platform's");
        let (h, _) = frame(&r).unwrap();
        assert!(r.release(h, -1) && r.off().is_none());
        assert!(r.release(h, 70), "twice: ours, never the platform's");
        assert!(r.off().unwrap().contains("not out") && f.0.lock().unwrap().closed == [70]);
        assert_eq!(frame(&r), None);
    }

    /// The link was lost: gpu-host makes a new reader and deletes the old one with its images.
    #[test]
    fn a_deleted_reader_takes_its_buffers() {
        let (r, f) = ring();
        let (a, b) = (frame(&r).unwrap(), frame(&r).unwrap());
        assert!(r.release(b.0, -1));
        r.reader_gone(READER + 1);
        assert!(r.buffer(a.0).is_some());
        r.reader_gone(READER);
        settle(&r, 10);
        assert_eq!((r.buffer(a.0), f.0.lock().unwrap().gone.clone()), (None, vec![0x1000 * a.1 as usize]));
        // The one that was back is used again, then a new one: never the id the app may still show.
        assert_eq!((frame(&r).unwrap().1, frame(&r).unwrap().1, r.off()), (b.1, 3, None));
    }

    #[test]
    fn a_frame_not_drawn_is_vulkans_and_a_fault_ends_it() {
        let (r, f) = ring();
        assert_eq!((frame_as(&r, 1, LIKE, Drawn::No), r.off()), (None, None));
        assert_eq!(frame(&r).unwrap().1, 1, "the same buffer serves the next frame");
        assert_eq!(frame_as(&r, 1, LIKE, Drawn::Fault), None);
        assert!(r.off().unwrap().contains("fault") && f.0.lock().unwrap().gone.is_empty(), "the GPU may still write into it");
        assert_eq!(frame(&r), None);
    }

    #[test]
    fn another_layout_or_size() {
        let (r, f) = ring();
        let (h, _) = frame(&r).unwrap();
        r.release(h, 80);
        let small = Shape { width: 390, height: 870, stride: 800, format: 1 };
        assert_eq!(frame_as(&r, 1, small, Drawn::Yes).unwrap().1, 2, "a window of another size: new buffers");
        {
            let w = f.0.lock().unwrap();
            assert_eq!((&w.gone, &w.closed), (&vec![0x1000], &vec![80]));
        }
        assert_eq!(r.off(), None);
        f.0.lock().unwrap().stride = 832;
        assert_eq!(frame_as(&r, 1, LIKE, Drawn::Yes), None);
        assert!(r.off().unwrap().contains("832"));
    }

    /// The window's buffers and ours together are never more than the app keeps, and none of ours comes while the window still shows new ones.
    #[test]
    fn the_app_has_room_for_sixteen() {
        for (window, ours) in [(3, 6), (10, 6), (11, 5), (13, 3), (15, 1)] {
            let f = Fake(Arc::new(Mutex::new(World { stride: 800, ..Default::default() })));
            let r = Ring::new(f.clone());
            assert_eq!(frame(&r), None, "nothing is known of the window yet");
            settle(&r, window);
            r.seen(0x5000 + window - 1);
            assert_eq!(std::iter::from_fn(|| frame(&r)).count(), ours, "{window}");
            assert!(r.off().is_none() && f.0.lock().unwrap().made.len() == ours);
        }
        let (r, _) = ring();
        r.seen(0x7777);
        assert_eq!((frame(&r), r.off()), (None, None), "a new one of the window's: wait");
        let r = Ring::new(Fake(Arc::new(Mutex::new(World { stride: 800, ..Default::default() }))));
        settle(&r, 16);
        assert!(frame(&r).is_none() && r.off().unwrap().contains("no room in the app"));
    }

    #[test]
    fn off_unless_asked_for() {
        assert!(asked(Some("1"), true));
        assert!(!asked(Some("1"), false) && !asked(None, true) && !asked(Some("0"), true) && !asked(Some(""), true));
    }
}
