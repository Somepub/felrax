#[derive(Debug, Clone, Copy)]
pub struct Cp {
    pub x: f64,
    pub y: f64,
}

impl Cp {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn lerp(&self, other: &Cp, t: f64) -> Cp {
        Cp {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    pub fn dist(&self, other: &Cp) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn angle_to(&self, other: &Cp) -> f64 {
        (other.y - self.y).atan2(other.x - self.x)
    }

    pub fn offset(&self, angle: f64, dist: f64) -> Cp {
        Cp {
            x: self.x + angle.cos() * dist,
            y: self.y + angle.sin() * dist,
        }
    }

    pub fn midpoint(&self, other: &Cp) -> Cp {
        self.lerp(other, 0.5)
    }
}
