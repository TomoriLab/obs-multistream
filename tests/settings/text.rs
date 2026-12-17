use super::Text;
#[test]
fn utf16_selection_clamps_to_boundaries() {
    let mut t = Text::new("A𠮷한");
    t.select_utf16(1..3);
    assert_eq!(t.selection(), 1..5);
    assert_eq!(t.to_utf16(t.selection()), 1..3);
    t.select_utf16(3..usize::MAX);
    assert_eq!(t.selection(), 5..8);
    t.select_utf16(std::ops::Range { start: 3, end: 1 });
    assert!(t.selection().is_empty());
}

#[test]
fn korean_composition_replaces_marked_text_in_place() {
    let mut t = Text::new("중계");
    t.select_utf16(1..2);
    assert!(t.replace(None, "ㄱ", true, Some(1..1)));
    assert_eq!(t.value, "중ㄱ");
    assert!(t.replace(None, "계", false, None));
    assert_eq!(t.value, "중계");
    assert_eq!(t.selection(), 6..6);
    assert_eq!(t.marked, None);
}

#[test]
fn edit_removes_whole_graphemes() {
    let mut t = Text::new("서버e\u{301}");
    t.delete(true);
    assert_eq!(t.value, "서버");
    t.move_to(0, false);
    t.delete(false);
    assert_eq!(t.value, "버");
}

#[test]
fn reject_multiline_and_oversized_paste_without_mutation() {
    let mut t = Text::new("기존 주소");
    assert!(!t.replace(None, "\n", false, None));
    assert!(!t.replace(None, &"가".repeat(5000), false, None));
    assert_eq!(t.value, "기존 주소");
}
