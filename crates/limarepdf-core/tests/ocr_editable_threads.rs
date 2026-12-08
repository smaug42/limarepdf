//! Recognised text made editable on many threads at once, in a program of its own: it keeps
//! every core busy for seconds, which would slow the tests run beside it that time their work.

use image::{GrayImage, Luma};
use limarepdf_core::find_lines_seam::answered;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Each line's print is looked for, as making text editable does, on four pages of lettered rows
/// at once, a line in Chinese, Japanese or Korean every four, each page looked at 25 times on
/// eight threads of their own, and every look ends (#410: a page's slope was measured on rayon's
/// threads as the first such line needed it, and one of them, waiting in the measure, took up the
/// look for another such line, which waited for the measure that thread was making: every thread
/// stopped, as the tests' runs on Windows did now and then. This test stopped so in each of ten
/// runs, within 30 of its 100 looks).
#[test]
fn lines_are_found_while_the_slope_is_measured() {
    // Letters 22 by 30 pixels every 40 across, in rows every 60 down; a line a row, of five words
    // of three letters.
    let letters = |x: u32, y: u32| Luma([if x % 40 < 22 && y % 60 < 30 { 0 } else { 255 }]);
    let page = Arc::new(GrayImage::from_fn(850, 700, letters));
    let line = |i: usize| {
        let y = 60.0 * i as f32;
        let words = (0..5).map(|k| {
            let x = 160.0 * k as f32;
            [x, y, x + 102.0, y + 30.0]
        });
        (words.collect(), i.is_multiple_of(4))
    };
    let lines: Arc<Vec<(Vec<[f32; 4]>, bool)>> = Arc::new((0..11).map(line).collect());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build();
    let pool = Arc::new(pool.expect("eight threads"));
    let (done, ended) = mpsc::channel();
    for _ in 0..4 {
        let (pool, page, lines, done) = (pool.clone(), page.clone(), lines.clone(), done.clone());
        std::thread::spawn(move || {
            for _ in 0..25 {
                let found = pool.install(|| answered(&page, &lines));
                done.send(found).expect("the test waits");
            }
        });
    }
    drop(done);
    for _ in 0..4 * 25 {
        let found = ended.recv_timeout(Duration::from_secs(60));
        assert_eq!(found, Ok(11), "every thread stopped");
    }
}
