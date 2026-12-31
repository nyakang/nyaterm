use std::{borrow::Cow, sync::Barrier, thread};

use nyaterm_i18n::{preload, tr_locale_static};

#[test]
fn concurrent_first_lookups_and_preloads_share_the_same_messages() {
    // A separate integration test binary ensures the bundle starts uninitialized.
    let barrier = Barrier::new(8);
    thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|index| {
                let start = &barrier;
                scope.spawn(move || {
                    start.wait();
                    if index % 2 == 0 {
                        preload().unwrap();
                    }
                    let Cow::Borrowed(name) = tr_locale_static("ja", "language.name") else {
                        panic!("a bundled message should be borrowed");
                    };
                    assert_eq!(name, "日本語");
                    name
                })
            })
            .collect();
        let names: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        preload().unwrap();
        assert!(names.iter().all(|name| std::ptr::eq(*name, names[0])));
    });
}
