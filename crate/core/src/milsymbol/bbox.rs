#[derive(Debug, Clone, Copy)]
pub struct BBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Default for BBox {
    fn default() -> Self {
        Self {
            x1: 100.0,
            y1: 100.0,
            x2: 100.0,
            y2: 100.0,
        }
    }
}

impl BBox {
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        Self { x1, y1, x2, y2 }
    }

    pub fn width(&self) -> f64 {
        self.x2 - self.x1
    }

    pub fn height(&self) -> f64 {
        self.y2 - self.y1
    }

    pub fn merge(&mut self, o: &BBox) {
        if o.x1 < self.x1 {
            self.x1 = o.x1;
        }
        if o.y1 < self.y1 {
            self.y1 = o.y1;
        }
        if o.x2 > self.x2 {
            self.x2 = o.x2;
        }
        if o.y2 > self.y2 {
            self.y2 = o.y2;
        }
    }

    pub fn merge_opt(
        &mut self,
        x1: Option<f64>,
        y1: Option<f64>,
        x2: Option<f64>,
        y2: Option<f64>,
    ) {
        if let Some(v) = x1 {
            if v < self.x1 {
                self.x1 = v;
            }
        }
        if let Some(v) = y1 {
            if v < self.y1 {
                self.y1 = v;
            }
        }
        if let Some(v) = x2 {
            if v > self.x2 {
                self.x2 = v;
            }
        }
        if let Some(v) = y2 {
            if v > self.y2 {
                self.y2 = v;
            }
        }
    }
}
