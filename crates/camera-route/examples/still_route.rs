// Spike, not to ship: a route that holds one pose, for a level with no portal
// for `generate-camera-route` to walk.
// Usage: still_route <map.prl> <x> <y> <z> <yaw deg> <pitch deg> <poses> > route.txt

use glam::Vec3;
use postretro_camera_route::{
    CADENCE_HZ, DEFAULT_ASPECT, DEFAULT_HFOV_DEGREES, PoseFile, Projection, RouteHeader,
    RouteOrigin, RoutePose, bake_identity, format_pose_file,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [map, numbers @ ..] = &args[..] else {
        panic!("usage: still_route <map.prl> <x> <y> <z> <yaw deg> <pitch deg> <poses>");
    };
    let numbers: Vec<f32> = numbers
        .iter()
        .map(|number| number.parse().expect("a number"))
        .collect();
    let [x, y, z, yaw, pitch, poses] = numbers[..] else {
        panic!("six numbers follow the map");
    };
    let world = postretro_level_loader::load_prl(map).expect("load the level");
    let pose = RoutePose {
        eye: Vec3::new(x, y, z),
        yaw: yaw.to_radians(),
        pitch: pitch.to_radians(),
        walk: None,
        cut: false,
    };
    let file = PoseFile {
        header: RouteHeader {
            origin: RouteOrigin::Recorded,
            params: Vec::new(),
            projection: Projection {
                hfov_degrees: DEFAULT_HFOV_DEGREES,
                aspect: DEFAULT_ASPECT,
            },
            bake: bake_identity(map, &world),
            cadence_hz: CADENCE_HZ,
            spawn: None,
        },
        poses: vec![pose; poses as usize],
    };
    print!("{}", format_pose_file(&file));
}
