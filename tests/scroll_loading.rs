use hongguo_reader_demo::scroll_loading::BottomLatch;

#[test]
fn bottom_loading_requires_fresh_user_intent_and_never_retries_itself() {
    let mut latch = BottomLatch::default();
    assert!(!latch.update(1, true, false, true)); // initial/restored bottom
    assert!(!latch.update(1, false, true, true));
    assert!(latch.update(1, true, false, true));
    assert!(!latch.update(1, true, true, true)); // same page, including failure
    assert!(!latch.update(2, true, false, true)); // appended page/next chapter
    assert!(!latch.update(2, false, true, false)); // disabled cannot arm
    assert!(!latch.update(2, true, false, true));
    assert!(latch.update(2, true, true, true)); // deliberate bottom gesture
}
