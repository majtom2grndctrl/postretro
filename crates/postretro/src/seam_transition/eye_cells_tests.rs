use super::*;

const GUEST: Viewer = Viewer::Remote(Seat(1));

fn following(eyes: &[(Viewer, Option<u32>)]) -> EyeCells {
    let mut cells = EyeCells::default();
    cells.follow(eyes.iter().copied());
    cells
}

#[test]
fn an_eye_in_a_wall_counts_as_in_its_last_open_cell() {
    let mut cells = following(&[(Viewer::Local, Some(4)), (GUEST, None)]);
    assert_eq!(cells.of(GUEST), None, "it has been in no open cell");
    cells.follow([(Viewer::Local, None), (GUEST, Some(7))]);
    assert_eq!(cells.of(Viewer::Local), Some(4));
    cells.follow([(Viewer::Local, None), (GUEST, None)]);
    assert_eq!(cells.of(Viewer::Local), Some(4), "however long it stays");
    assert_eq!(cells.of(GUEST), Some(7));
}

#[test]
fn an_eye_that_left_is_forgotten() {
    let mut cells = following(&[(Viewer::Local, Some(4)), (GUEST, Some(7))]);
    cells.follow([(Viewer::Local, Some(4))]);
    assert!(!cells.any_in(&[7]));
    cells.follow([(Viewer::Local, Some(4)), (GUEST, None)]);
    assert_eq!(cells.of(GUEST), None, "back in a wall, it was nowhere");
}

#[test]
fn any_players_eye_counts_as_in_its_cell() {
    let cells = following(&[(Viewer::Local, Some(4)), (GUEST, Some(7))]);
    for (held, among) in [
        (true, &[1, 4][..]),
        (true, &[7, 9]),
        (false, &[1, 5, 9]),
        (false, &[]),
    ] {
        assert_eq!(cells.any_in(among), held, "{among:?}");
    }
}
