use super::bbox::BBox;
use super::render::Elem;
use super::types::*;

fn stroked_path(path_data: String, color: &str, stroke_width: f64) -> Elem {
    let mut e = Elem::path_dyn(path_data);
    e.fill = Some("");
    e.stroke = Some(color.into());
    e.stroke_width = Some(stroke_width);
    e
}

fn stroked_circle(cx: f64, cy: f64, r: f64, color: &str, stroke_width: f64) -> Elem {
    let mut e = Elem::circle(cx, cy, r);
    e.fill = Some("");
    e.stroke = Some(color.into());
    e.stroke_width = Some(stroke_width);
    e
}

fn filled_circle(cx: f64, cy: f64, r: f64, color: &str, stroke_width: f64) -> Elem {
    let mut e = Elem::circle(cx, cy, r);
    e.fill_dyn = Some(color.into());
    e.stroke = Some(color.into());
    e.stroke_width = Some(stroke_width);
    e
}

fn filled_path(path_data: String, color: &str, stroke_width: f64) -> Elem {
    let mut e = Elem::path_dyn(path_data);
    e.fill_dyn = Some(color.into());
    e.stroke = Some(color.into());
    e.stroke_width = Some(stroke_width);
    e
}

pub fn push_echelon(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    ech: Echelon,
    global_bbox: &BBox,
    color: &str,
    stroke_width: f64,
    inst_pad: f64,
) {
    if color.is_empty() {
        return;
    }
    let top_y = global_bbox.y1 - inst_pad;

    match ech {
        Echelon::TeamCrew => {
            let mut c = Elem::circle(100.0, top_y - 20.0, 15.0);
            c.fill = Some("");
            c.stroke = Some(color.into());
            c.stroke_width = Some(stroke_width);
            elems.push(c);
            elems.push(stroked_path(
                format!("M80,{} L120,{}", top_y - 10.0, top_y - 30.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, Some(top_y - 40.0), None, None);
        }
        Echelon::Squad => {
            elems.push(filled_circle(100.0, top_y - 20.0, 7.5, color, stroke_width));
            bbox.merge_opt(None, Some(top_y - 27.5), None, None);
        }
        Echelon::Section => {
            elems.push(filled_circle(85.0, top_y - 20.0, 7.5, color, stroke_width));
            elems.push(filled_circle(115.0, top_y - 20.0, 7.5, color, stroke_width));
            bbox.merge_opt(None, Some(top_y - 27.5), None, None);
        }
        Echelon::PlatoonDetachment => {
            for cx in [70.0, 100.0, 130.0] {
                elems.push(filled_circle(cx, top_y - 20.0, 7.5, color, stroke_width));
            }
            bbox.merge_opt(None, Some(top_y - 27.5), None, None);
        }
        Echelon::CompanyBatteryTroop => {
            elems.push(stroked_path(
                format!("M100,{} L100,{}", top_y - 10.0, top_y - 35.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, Some(top_y - 40.0), None, None);
        }
        Echelon::BattalionSquadron => {
            for x in [90.0, 110.0] {
                elems.push(stroked_path(
                    format!("M{},{} L{},{}", x, top_y - 10.0, x, top_y - 35.0),
                    color,
                    stroke_width,
                ));
            }
            bbox.merge_opt(None, Some(top_y - 40.0), None, None);
        }
        Echelon::RegimentGroup => {
            for x in [80.0, 100.0, 120.0] {
                elems.push(stroked_path(
                    format!("M{},{} L{},{}", x, top_y - 10.0, x, top_y - 35.0),
                    color,
                    stroke_width,
                ));
            }
            bbox.merge_opt(None, Some(top_y - 40.0), None, None);
        }
        Echelon::Brigade => {
            elems.push(stroked_path(
                format!("M87.5,{} l25,-25 m0,25 l-25,-25", top_y - 10.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, Some(top_y - 40.0), None, None);
        }
        Echelon::Division => {
            elems.push(stroked_path(
                format!(
                    "M70,{} l25,-25 m0,25 l-25,-25 M105,{} l25,-25 m0,25 l-25,-25",
                    top_y - 10.0,
                    top_y - 10.0
                ),
                color,
                stroke_width,
            ));
            bbox.merge_opt(Some(70.0), Some(top_y - 40.0), Some(130.0), None);
        }
        Echelon::CorpsMef => {
            elems.push(stroked_path(format!(
                "M52.5,{} l25,-25 m0,25 l-25,-25 M87.5,{} l25,-25 m0,25 l-25,-25 M122.5,{} l25,-25 m0,25 l-25,-25",
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0
            ), color, stroke_width));
            bbox.merge_opt(Some(52.5), Some(top_y - 40.0), Some(147.5), None);
        }
        Echelon::Army => {
            elems.push(stroked_path(format!(
                "M35,{} l25,-25 m0,25 l-25,-25 M70,{} l25,-25 m0,25 l-25,-25 M105,{} l25,-25 m0,25 l-25,-25 M140,{} l25,-25 m0,25 l-25,-25",
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0
            ), color, stroke_width));
            bbox.merge_opt(Some(35.0), Some(top_y - 40.0), Some(165.0), None);
        }
        Echelon::ArmyGroupFront => {
            elems.push(stroked_path(format!(
                "M17.5,{} l25,-25 m0,25 l-25,-25 M52.5,{} l25,-25 m0,25 l-25,-25 M87.5,{} l25,-25 m0,25 l-25,-25 M122.5,{} l25,-25 m0,25 l-25,-25 M157.5,{} l25,-25 m0,25 l-25,-25",
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0
            ), color, stroke_width));
            bbox.merge_opt(Some(17.5), Some(top_y - 40.0), Some(182.5), None);
        }
        Echelon::RegionTheater => {
            elems.push(stroked_path(format!(
                "M0,{} l25,-25 m0,25 l-25,-25 M35,{} l25,-25 m0,25 l-25,-25 M70,{} l25,-25 m0,25 l-25,-25 M105,{} l25,-25 m0,25 l-25,-25 M140,{} l25,-25 m0,25 l-25,-25 M175,{} l25,-25 m0,25 l-25,-25",
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0,
                top_y - 10.0
            ), color, stroke_width));
            bbox.merge_opt(Some(0.0), Some(top_y - 40.0), Some(200.0), None);
        }
        Echelon::Command => {
            elems.push(stroked_path(
                format!(
                    "M70,{} l25,0 m-12.5,12.5 l0,-25 M105,{} l25,0 m-12.5,12.5 l0,-25",
                    top_y - 22.5,
                    top_y - 22.5
                ),
                color,
                stroke_width,
            ));
            bbox.merge_opt(Some(70.0), Some(top_y - 40.0), Some(130.0), None);
        }
    }
}

pub fn push_mobility(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    mob: Mobility,
    global_bbox: &BBox,
    color: &str,
    stroke_width: f64,
) {
    if color.is_empty() {
        return;
    }
    let base_y = global_bbox.y2;

    match mob {
        Mobility::WheeledLimited => {
            elems.push(stroked_path(
                format!("M 53,{} l 94,0", base_y + 1.0),
                color,
                stroke_width,
            ));
            elems.push(stroked_circle(58.0, base_y + 8.0, 8.0, color, stroke_width));
            elems.push(stroked_circle(
                142.0,
                base_y + 8.0,
                8.0,
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, None, Some(base_y + 16.0));
        }
        Mobility::WheeledCrossCountry => {
            elems.push(stroked_path(
                format!("M 53,{} l 94,0", base_y + 1.0),
                color,
                stroke_width,
            ));
            for cx in [58.0, 100.0, 142.0] {
                elems.push(stroked_circle(cx, base_y + 8.0, 8.0, color, stroke_width));
            }
            bbox.merge_opt(None, None, None, Some(base_y + 16.0));
        }
        Mobility::Tracked => {
            elems.push(stroked_path(
                format!(
                    "M 53,{} l 100,0 c15,0 15,15 0,15 l -100,0 c-15,0 -15,-15 0,-15",
                    base_y + 1.0
                ),
                color,
                stroke_width,
            ));
            bbox.merge_opt(Some(42.0), None, Some(168.0), Some(base_y + 18.0));
        }
        Mobility::WheeledAndTracked => {
            elems.push(stroked_circle(58.0, base_y + 8.0, 8.0, color, stroke_width));
            elems.push(stroked_path(
                format!(
                    "M 83,{} l 70,0 c15,0 15,15 0,15 l -70,0 c-15,0 -15,-15 0,-15",
                    base_y + 1.0
                ),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, Some(168.0), Some(base_y + 16.0));
        }
        Mobility::Towed => {
            elems.push(stroked_path(
                format!("M 63,{} l 74,0", base_y + 1.0),
                color,
                stroke_width,
            ));
            elems.push(stroked_circle(58.0, base_y + 3.0, 8.0, color, stroke_width));
            elems.push(stroked_circle(
                142.0,
                base_y + 3.0,
                8.0,
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, None, Some(base_y + 10.0));
        }
        Mobility::Rail => {
            elems.push(stroked_path(
                format!("M 53,{} l 96,0", base_y + 1.0),
                color,
                stroke_width,
            ));
            for cx in [58.0, 73.0, 127.0, 142.0] {
                elems.push(stroked_circle(cx, base_y + 8.0, 8.0, color, stroke_width));
            }
            bbox.merge_opt(None, None, None, Some(base_y + 16.0));
        }
        Mobility::OverSnow => {
            elems.push(stroked_path(
                format!("M 50,{} l10,10 90,0", base_y - 9.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, None, Some(base_y + 9.0));
        }
        Mobility::Sled => {
            elems.push(stroked_path(
                format!(
                    "M 145,{} c15,0 15,15 0,15 l -90,0 c-15,0 -15,-15 0,-15",
                    base_y - 12.0
                ),
                color,
                stroke_width,
            ));
            bbox.merge_opt(Some(42.0), None, Some(168.0), Some(base_y + 15.0));
        }
        Mobility::PackAnimals => {
            elems.push(stroked_path(
                format!("M 80,{} l 10,-20 10,20 10,-20 10,20", base_y + 20.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, None, Some(base_y + 20.0));
        }
        Mobility::Barge => {
            elems.push(stroked_path(
                format!("M 50,{} l 100,0 c0,10 -100,10 -100,0", base_y + 1.0),
                color,
                stroke_width,
            ));
            bbox.merge_opt(None, None, None, Some(base_y + 10.0));
        }
        Mobility::Amphibious => {
            elems.push(stroked_path(format!(
                "M 65,{} c 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0",
                base_y + 10.0
            ), color, stroke_width));
            bbox.merge_opt(None, None, None, Some(base_y + 20.0));
        }
        Mobility::ShortTowedArray => {
            elems.push(filled_path(format!(
                "M 50,{} l 100,0 M50,{} l10,0 0,10 -10,0 z M150,{} l-10,0 0,10 10,0 z M100,{} l5,5 -5,5 -5,-5 z",
                base_y + 5.0,
                base_y,
                base_y,
                base_y
            ), color, stroke_width));
            bbox.merge_opt(None, None, None, Some(base_y + 10.0));
        }
        Mobility::LongTowedArray => {
            elems.push(filled_path(format!(
                "M 50,{} l 100,0 M50,{} l10,0 0,10 -10,0 z M150,{} l-10,0 0,10 10,0 z M105,{} l-10,0 0,10 10,0 z M75,{} l5,5 -5,5 -5,-5 z M125,{} l5,5 -5,5 -5,-5 z",
                base_y + 5.0,
                base_y,
                base_y,
                base_y,
                base_y,
                base_y
            ), color, stroke_width));
            bbox.merge_opt(None, None, None, Some(base_y + 10.0));
        }
    }
}

pub fn push_condition(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    cond: Condition,
    global_bbox: &BBox,
    color: &str,
    stroke_width: f64,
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
        let y_start = global_bbox.y2 + if has_mob { 25.0 } else { 5.0 };
        let mut e = Elem::path_dyn(format!(
            "M{},{} l{},0 0,25 -{},0 z",
            global_bbox.x1,
            y_start,
            global_bbox.width(),
            global_bbox.width()
        ));
        e.fill_dyn = Some(bar_color.into());
        e.stroke = Some(color.into());
        e.stroke_width = Some(stroke_width);
        elems.push(e);
        bbox.merge_opt(None, None, None, Some(y_start + 25.0));
        return;
    }

    if matches!(cond, Condition::Damaged | Condition::Destroyed) {
        let mut e = Elem::path("M150,20 L50,180");
        e.fill = Some("");
        e.stroke = Some(color.into());
        e.stroke_width = Some(stroke_width * 2.0);
        elems.push(e);
        bbox.merge_opt(None, Some(20.0), None, Some(180.0));
    }
    if cond == Condition::Destroyed {
        let mut e = Elem::path("M50,20 L150,180");
        e.fill = Some("");
        e.stroke = Some(color.into());
        e.stroke_width = Some(stroke_width * 2.0);
        elems.push(e);
    }
}
