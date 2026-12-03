//! mirror-of: net.minecraft.core.Direction
//! mirror-of: net.minecraft.core.Direction.Axis
//! mirror-of: net.minecraft.core.Direction.Plane

use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

/// Vanilla enum declaration order.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum Direction {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl Direction {
    pub const ALL: [Self; 6] = [Self::Down, Self::Up, Self::North, Self::South, Self::West, Self::East];

    pub fn values() -> &'static [Self; 6] {
        if mutant("direction-order") {
            &REVERSED_DIRECTIONS
        } else {
            &Self::ALL
        }
    }

    pub const fn step(self) -> BlockPos {
        match self {
            Self::Down => BlockPos::new(0, -1, 0),
            Self::Up => BlockPos::new(0, 1, 0),
            Self::North => BlockPos::new(0, 0, -1),
            Self::South => BlockPos::new(0, 0, 1),
            Self::West => BlockPos::new(-1, 0, 0),
            Self::East => BlockPos::new(1, 0, 0),
        }
    }

    pub const fn axis(self) -> Axis {
        match self {
            Self::Down | Self::Up => Axis::Y,
            Self::North | Self::South => Axis::Z,
            Self::West | Self::East => Axis::X,
        }
    }

    pub const fn axis_direction(self) -> AxisDirection {
        match self {
            Self::Down | Self::North | Self::West => AxisDirection::Negative,
            _ => AxisDirection::Positive,
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    pub const fn data_value(self) -> i32 {
        self as i32
    }

    pub fn from_3d_data_value(value: i32) -> Self {
        let index = value.wrapping_rem(6).wrapping_abs() as usize;
        Self::ALL[index]
    }

    pub fn from_2d_data_value(value: i32) -> Self {
        let index = value.wrapping_rem(4).wrapping_abs() as usize;
        [Self::South, Self::West, Self::North, Self::East][index]
    }

    pub fn get_random(random: &mut impl BitRandom) -> Self {
        Self::ALL[random.next_int_bound(6) as usize]
    }

    pub fn all_shuffled(random: &mut impl BitRandom) -> Vec<Self> {
        crate::features::util::shuffled_copy(&Self::ALL, random)
    }

    pub fn shuffled_copy(random: &mut impl BitRandom) -> Vec<Self> {
        Self::all_shuffled(random)
    }

    pub fn closest(x: f64, y: f64, z: f64) -> Self {
        let (mut best, mut score) = (Self::North, f64::NEG_INFINITY);
        for direction in Self::ALL {
            let step = direction.step();
            let candidate = x * step.x as f64 + y * step.y as f64 + z * step.z as f64;
            if candidate > score {
                best = direction;
                score = candidate;
            }
        }
        best
    }

    pub fn clockwise(self, axis: Axis) -> Self {
        match (self, axis) {
            (Self::North, Axis::Y) => Self::East,
            (Self::East, Axis::Y) => Self::South,
            (Self::South, Axis::Y) => Self::West,
            (Self::West, Axis::Y) => Self::North,
            (Self::Up, Axis::X) => Self::North,
            (Self::North, Axis::X) => Self::Down,
            (Self::Down, Axis::X) => Self::South,
            (Self::South, Axis::X) => Self::Up,
            (Self::Up, Axis::Z) => Self::East,
            (Self::East, Axis::Z) => Self::Down,
            (Self::Down, Axis::Z) => Self::West,
            (Self::West, Axis::Z) => Self::Up,
            _ => self,
        }
    }

    pub fn counter_clockwise(self, axis: Axis) -> Self {
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.clockwise(axis) == self)
            .unwrap_or(self)
    }
}

const REVERSED_DIRECTIONS: [Direction; 6] = [
    Direction::East,
    Direction::West,
    Direction::South,
    Direction::North,
    Direction::Up,
    Direction::Down,
];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];
    pub const fn values() -> &'static [Self; 3] {
        &Self::ALL
    }
    pub const fn choose_i32(self, x: i32, y: i32, z: i32) -> i32 {
        match self {
            Self::X => x,
            Self::Y => y,
            Self::Z => z,
        }
    }
    pub const fn choose_i64(self, x: i64, y: i64, z: i64) -> i64 {
        match self {
            Self::X => x,
            Self::Y => y,
            Self::Z => z,
        }
    }
    pub const fn choose_f64(self, x: f64, y: f64, z: f64) -> f64 {
        match self {
            Self::X => x,
            Self::Y => y,
            Self::Z => z,
        }
    }
    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::X | Self::Z)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AxisDirection {
    Positive,
    Negative,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Plane {
    Horizontal,
    Vertical,
}

impl Plane {
    pub const fn directions(self) -> &'static [Direction] {
        match self {
            Self::Horizontal => &[Direction::North, Direction::East, Direction::South, Direction::West],
            Self::Vertical => &[Direction::Up, Direction::Down],
        }
    }
    pub fn get_random_direction(self, random: &mut impl BitRandom) -> Direction {
        let directions = self.directions();
        directions[random.next_int_bound(directions.len() as i32) as usize]
    }
    pub fn shuffled_copy(self, random: &mut impl BitRandom) -> Vec<Direction> {
        crate::features::util::shuffled_copy(self.directions(), random)
    }
    pub const fn test(self, direction: Direction) -> bool {
        direction.axis().is_horizontal() == matches!(self, Self::Horizontal)
    }
    pub fn get_random_axis(self, random: &mut impl BitRandom) -> Axis {
        let axes = self.axes();
        axes[random.next_int_bound(axes.len() as i32) as usize]
    }

    pub const fn axes(self) -> &'static [Axis] {
        match self {
            Self::Horizontal => &[Axis::X, Axis::Z],
            Self::Vertical => &[Axis::Y],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::random::LegacyRandomSource;

    #[test]
    fn enum_tables_and_steps_match_vanilla_order() {
        assert_eq!(
            Direction::values(),
            &[
                Direction::Down,
                Direction::Up,
                Direction::North,
                Direction::South,
                Direction::West,
                Direction::East
            ]
        );
        assert_eq!(Direction::from_2d_data_value(0), Direction::South);
        assert_eq!(Direction::from_2d_data_value(1), Direction::West);
        assert_eq!(Direction::from_2d_data_value(-1), Direction::West);
        assert_eq!(Direction::from_2d_data_value(-4), Direction::South);
        assert_eq!(Direction::from_3d_data_value(-1), Direction::Up);
        assert_eq!(Direction::from_3d_data_value(-6), Direction::Down);
        assert_eq!(Direction::Down.opposite(), Direction::Up);
        assert_eq!(Direction::North.step(), BlockPos::new(0, 0, -1));
        assert_eq!(Direction::North.clockwise(Axis::Y), Direction::East);
    }

    #[test]
    fn plane_random_uses_bit_defaults() {
        let mut random = LegacyRandomSource::new(42);
        let direction = Plane::Horizontal.get_random_direction(&mut random);
        assert!(Plane::Horizontal.test(direction));
        assert_eq!(Plane::Vertical.directions().len(), 2);
    }

    #[test]
    fn horizontal_axis_selection_uses_bounded_int_draw() {
        let mut actual = LegacyRandomSource::new(42);
        let mut expected = LegacyRandomSource::new(42);
        let expected_axis = [Axis::X, Axis::Z][expected.next_int_bound(2) as usize];
        assert_eq!(Plane::Horizontal.get_random_axis(&mut actual), expected_axis);
        assert_eq!(actual.next_int(), expected.next_int());
    }

    #[test]
    fn vertical_axis_selection_still_consumes_random_int_one() {
        let mut actual = LegacyRandomSource::new(42);
        let mut expected = LegacyRandomSource::new(42);
        assert_eq!(Plane::Vertical.get_random_axis(&mut actual), Axis::Y);
        assert_eq!(expected.next_int_bound(1), 0);
        assert_eq!(actual.next_int(), expected.next_int());
    }
}
