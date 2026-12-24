//! Military symbol modifiers for the military symbol renderer.

use super::render::Elem;
use super::{Condition, Echelon, Mobility};
use crate::bbox::BBox;

pub struct ModifierCtx<'a> {
    pub elems: &'a mut Vec<Elem>,
    pub bbox: &'a mut BBox,
    pub color: &'a str,
    pub stroke_width: f64,
}

impl<'a> ModifierCtx<'a> {
    pub fn new(
        elems: &'a mut Vec<Elem>,
        bbox: &'a mut BBox,
        color: &'a str,
        stroke_width: f64,
    ) -> Self {
        Self {
            elems,
            bbox,
            color,
            stroke_width,
        }
    }

    fn stroked_path(&mut self, path_data: String) {
        let mut e = Elem::path_dyn(path_data);
        e.fill = Some("");
        e.stroke = Some(self.color.into());
        e.stroke_width = Some(self.stroke_width);
        self.elems.push(e);
    }

    fn filled_path(&mut self, path_data: String) {
        let mut e = Elem::path_dyn(path_data);
        e.fill_dyn = Some(self.color.into());
        e.stroke = Some(self.color.into());
        e.stroke_width = Some(self.stroke_width);
        self.elems.push(e);
    }

    fn stroked_circle(&mut self, cx: f64, cy: f64, r: f64) {
        let mut e = Elem::circle(cx, cy, r);
        e.fill = Some("");
        e.stroke = Some(self.color.into());
        e.stroke_width = Some(self.stroke_width);
        self.elems.push(e);
    }

    fn filled_circle(&mut self, cx: f64, cy: f64, r: f64) {
        let mut e = Elem::circle(cx, cy, r);
        e.fill_dyn = Some(self.color.into());
        e.stroke = Some(self.color.into());
        e.stroke_width = Some(self.stroke_width);
        self.elems.push(e);
    }

    fn x_cross(&self, x: f64, y: f64) -> String {
        format!("M{},{} l25,-25 m0,25 l-25,-25", x, y)
    }

    fn x_crosses(&self, positions: &[f64], y: f64) -> String {
        positions
            .iter()
            .map(|x| self.x_cross(*x, y))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn push_echelon(&mut self, ech: Echelon, global_bbox: &BBox, inst_pad: f64) {
        if self.color.is_empty() {
            return;
        }
        let top = global_bbox.y1() - inst_pad;
        let y = top - 10.0;

        match ech {
            Echelon::TeamCrew => {
                self.stroked_circle(100.0, top - 20.0, 15.0);
                self.stroked_path(format!("M80,{} L120,{}", top - 10.0, top - 30.0));
                self.bbox.extend(None, Some(top - 40.0), None, None);
            }
            Echelon::Squad => {
                self.filled_circle(100.0, top - 20.0, 7.5);
                self.bbox.extend(None, Some(top - 27.5), None, None);
            }
            Echelon::Section => {
                self.filled_circle(85.0, top - 20.0, 7.5);
                self.filled_circle(115.0, top - 20.0, 7.5);
                self.bbox.extend(None, Some(top - 27.5), None, None);
            }
            Echelon::PlatoonDetachment => {
                for cx in [70.0, 100.0, 130.0] {
                    self.filled_circle(cx, top - 20.0, 7.5);
                }
                self.bbox.extend(None, Some(top - 27.5), None, None);
            }
            Echelon::CompanyBatteryTroop => {
                self.stroked_path(format!("M100,{} L100,{}", top - 10.0, top - 35.0));
                self.bbox.extend(None, Some(top - 40.0), None, None);
            }
            Echelon::BattalionSquadron => {
                for x in [90.0, 110.0] {
                    self.stroked_path(format!("M{},{} L{},{}", x, top - 10.0, x, top - 35.0));
                }
                self.bbox.extend(None, Some(top - 40.0), None, None);
            }
            Echelon::RegimentGroup => {
                for x in [80.0, 100.0, 120.0] {
                    self.stroked_path(format!("M{},{} L{},{}", x, top - 10.0, x, top - 35.0));
                }
                self.bbox.extend(None, Some(top - 40.0), None, None);
            }
            Echelon::Brigade => {
                self.stroked_path(self.x_crosses(&[87.5], y));
                self.bbox.extend(None, Some(top - 40.0), None, None);
            }
            Echelon::Division => {
                self.stroked_path(self.x_crosses(&[70.0, 105.0], y));
                self.bbox
                    .extend(Some(70.0), Some(top - 40.0), Some(130.0), None);
            }
            Echelon::CorpsMef => {
                self.stroked_path(self.x_crosses(&[52.5, 87.5, 122.5], y));
                self.bbox
                    .extend(Some(52.5), Some(top - 40.0), Some(147.5), None);
            }
            Echelon::Army => {
                self.stroked_path(self.x_crosses(&[35.0, 70.0, 105.0, 140.0], y));
                self.bbox
                    .extend(Some(35.0), Some(top - 40.0), Some(165.0), None);
            }
            Echelon::ArmyGroupFront => {
                self.stroked_path(self.x_crosses(&[17.5, 52.5, 87.5, 122.5, 157.5], y));
                self.bbox
                    .extend(Some(17.5), Some(top - 40.0), Some(182.5), None);
            }
            Echelon::RegionTheater => {
                self.stroked_path(self.x_crosses(&[0.0, 35.0, 70.0, 105.0, 140.0, 175.0], y));
                self.bbox
                    .extend(Some(0.0), Some(top - 40.0), Some(200.0), None);
            }
            Echelon::Command => {
                self.stroked_path(format!(
                    "M70,{} l25,0 m-12.5,12.5 l0,-25 M105,{} l25,0 m-12.5,12.5 l0,-25",
                    top - 22.5,
                    top - 22.5
                ));
                self.bbox
                    .extend(Some(70.0), Some(top - 40.0), Some(130.0), None);
            }
        }
    }

    pub fn push_mobility(&mut self, mob: Mobility, global_bbox: &BBox) {
        if self.color.is_empty() {
            return;
        }
        let by = global_bbox.y2();

        match mob {
            Mobility::WheeledLimited => {
                self.stroked_path(format!("M 53,{} l 94,0", by + 1.0));
                self.stroked_circle(58.0, by + 8.0, 8.0);
                self.stroked_circle(142.0, by + 8.0, 8.0);
                self.bbox.extend(None, None, None, Some(by + 16.0));
            }
            Mobility::WheeledCrossCountry => {
                self.stroked_path(format!("M 53,{} l 94,0", by + 1.0));
                for cx in [58.0, 100.0, 142.0] {
                    self.stroked_circle(cx, by + 8.0, 8.0);
                }
                self.bbox.extend(None, None, None, Some(by + 16.0));
            }
            Mobility::Tracked => {
                self.stroked_path(format!(
                    "M 53,{} l 100,0 c15,0 15,15 0,15 l -100,0 c-15,0 -15,-15 0,-15",
                    by + 1.0
                ));
                self.bbox
                    .extend(Some(42.0), None, Some(168.0), Some(by + 18.0));
            }
            Mobility::WheeledAndTracked => {
                self.stroked_circle(58.0, by + 8.0, 8.0);
                self.stroked_path(format!(
                    "M 83,{} l 70,0 c15,0 15,15 0,15 l -70,0 c-15,0 -15,-15 0,-15",
                    by + 1.0
                ));
                self.bbox.extend(None, None, Some(168.0), Some(by + 16.0));
            }
            Mobility::Towed => {
                self.stroked_path(format!("M 63,{} l 74,0", by + 1.0));
                self.stroked_circle(58.0, by + 3.0, 8.0);
                self.stroked_circle(142.0, by + 3.0, 8.0);
                self.bbox.extend(None, None, None, Some(by + 10.0));
            }
            Mobility::Rail => {
                self.stroked_path(format!("M 53,{} l 96,0", by + 1.0));
                for cx in [58.0, 73.0, 127.0, 142.0] {
                    self.stroked_circle(cx, by + 8.0, 8.0);
                }
                self.bbox.extend(None, None, None, Some(by + 16.0));
            }
            Mobility::OverSnow => {
                self.stroked_path(format!("M 50,{} l10,10 90,0", by - 9.0));
                self.bbox.extend(None, None, None, Some(by + 9.0));
            }
            Mobility::Sled => {
                self.stroked_path(format!(
                    "M 145,{} c15,0 15,15 0,15 l -90,0 c-15,0 -15,-15 0,-15",
                    by - 12.0
                ));
                self.bbox
                    .extend(Some(42.0), None, Some(168.0), Some(by + 15.0));
            }
            Mobility::PackAnimals => {
                self.stroked_path(format!("M 80,{} l 10,-20 10,20 10,-20 10,20", by + 20.0));
                self.bbox.extend(None, None, None, Some(by + 20.0));
            }
            Mobility::Barge => {
                self.stroked_path(format!("M 50,{} l 100,0 c0,10 -100,10 -100,0", by + 1.0));
                self.bbox.extend(None, None, None, Some(by + 10.0));
            }
            Mobility::Amphibious => {
                self.stroked_path(format!(
                    "M 65,{} c 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0",
                    by + 10.0
                ));
                self.bbox.extend(None, None, None, Some(by + 20.0));
            }
            Mobility::ShortTowedArray => {
                self.filled_path(format!(
                    "M 50,{} l 100,0 M50,{} l10,0 0,10 -10,0 z M150,{} l-10,0 0,10 10,0 z M100,{} l5,5 -5,5 -5,-5 z",
                    by + 5.0, by, by, by
                ));
                self.bbox.extend(None, None, None, Some(by + 10.0));
            }
            Mobility::LongTowedArray => {
                self.filled_path(format!(
                    "M 50,{} l 100,0 M50,{} l10,0 0,10 -10,0 z M150,{} l-10,0 0,10 10,0 z M105,{} l-10,0 0,10 10,0 z M75,{} l5,5 -5,5 -5,-5 z M125,{} l5,5 -5,5 -5,-5 z",
                    by + 5.0, by, by, by, by, by
                ));
                self.bbox.extend(None, None, None, Some(by + 10.0));
            }
        }
    }

    pub fn push_condition(
        &mut self,
        cond: Condition,
        global_bbox: &BBox,
        fill: bool,
        use_bar: bool,
        has_mob: bool,
    ) {
        if fill && use_bar {
            let bar_color = match cond {
                Condition::FullyCapable => "rgb(0,255,0)",
                Condition::Damaged => "rgb(255,255,0)",
                Condition::Destroyed => "rgb(255,0,0)",
                Condition::FullToCapacity => "rgb(0,180,240)",
            };
            let y_start = global_bbox.y2() + if has_mob { 25.0 } else { 5.0 };
            let mut e = Elem::path_dyn(format!(
                "M{},{} l{},0 0,25 -{},0 z",
                global_bbox.x1(),
                y_start,
                global_bbox.width(),
                global_bbox.width()
            ));
            e.fill_dyn = Some(bar_color.into());
            e.stroke = Some(self.color.into());
            e.stroke_width = Some(self.stroke_width);
            self.elems.push(e);
            self.bbox.extend(None, None, None, Some(y_start + 25.0));
            return;
        }

        if matches!(cond, Condition::Damaged | Condition::Destroyed) {
            let mut e = Elem::path("M150,20 L50,180");
            e.fill = Some("");
            e.stroke = Some(self.color.into());
            e.stroke_width = Some(self.stroke_width * 2.0);
            self.elems.push(e);
            self.bbox.extend(None, Some(20.0), None, Some(180.0));
        }
        if cond == Condition::Destroyed {
            let mut e = Elem::path("M50,20 L150,180");
            e.fill = Some("");
            e.stroke = Some(self.color.into());
            e.stroke_width = Some(self.stroke_width * 2.0);
            self.elems.push(e);
        }
    }
}
