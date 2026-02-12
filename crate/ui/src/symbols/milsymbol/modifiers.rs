use super::bbox::BBox;
use super::render::Elem;
use super::types::*;

pub fn push_echelon(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    ech: Echelon,
    gb: &BBox,
    col: &str,
    sw: f64,
    inst_pad: f64,
) {
    if col.is_empty() {
        return;
    }
    let yt = gb.y1 - inst_pad;

    macro_rules! se {
        ($d:expr) => {{
            let mut e = Elem::path_dyn($d);
            e.fill = Some("");
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            e
        }};
    }
    macro_rules! fc {
        ($cx:expr) => {{
            let mut e = Elem::circle($cx, yt - 20.0, 7.5);
            e.fill_dyn = Some(col.into());
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            e
        }};
    }

    match ech {
        Echelon::TeamCrew => {
            let mut c = Elem::circle(100.0, yt - 20.0, 15.0);
            c.fill = Some("");
            c.stroke = Some(col.into());
            c.stroke_width = Some(sw);
            elems.push(c);
            elems.push(se!(format!("M80,{} L120,{}", yt - 10.0, yt - 30.0)));
            bbox.merge_opt(None, Some(yt - 40.0), None, None);
        }
        Echelon::Squad => {
            elems.push(fc!(100.0));
            bbox.merge_opt(None, Some(yt - 27.5), None, None);
        }
        Echelon::Section => {
            elems.push(fc!(85.0));
            elems.push(fc!(115.0));
            bbox.merge_opt(None, Some(yt - 27.5), None, None);
        }
        Echelon::PlatoonDetachment => {
            for cx in [70.0, 100.0, 130.0] {
                elems.push(fc!(cx));
            }
            bbox.merge_opt(None, Some(yt - 27.5), None, None);
        }
        Echelon::CompanyBatteryTroop => {
            elems.push(se!(format!("M100,{} L100,{}", yt - 10.0, yt - 35.0)));
            bbox.merge_opt(None, Some(yt - 40.0), None, None);
        }
        Echelon::BattalionSquadron => {
            for x in [90.0, 110.0] {
                elems.push(se!(format!("M{},{} L{},{}", x, yt - 10.0, x, yt - 35.0)));
            }
            bbox.merge_opt(None, Some(yt - 40.0), None, None);
        }
        Echelon::RegimentGroup => {
            for x in [80.0, 100.0, 120.0] {
                elems.push(se!(format!("M{},{} L{},{}", x, yt - 10.0, x, yt - 35.0)));
            }
            bbox.merge_opt(None, Some(yt - 40.0), None, None);
        }
        Echelon::Brigade => {
            elems.push(se!(format!(
                "M87.5,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(None, Some(yt - 40.0), None, None);
        }
        Echelon::Division => {
            elems.push(se!(format!(
                "M70,{yt} l25,-25 m0,25 l-25,-25 M105,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(Some(70.0), Some(yt - 40.0), Some(130.0), None);
        }
        Echelon::CorpsMef => {
            elems.push(se!(format!(
                "M52.5,{yt} l25,-25 m0,25 l-25,-25 M87.5,{yt} l25,-25 m0,25 l-25,-25 M122.5,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(Some(52.5), Some(yt - 40.0), Some(147.5), None);
        }
        Echelon::Army => {
            elems.push(se!(format!(
                "M35,{yt} l25,-25 m0,25 l-25,-25 M70,{yt} l25,-25 m0,25 l-25,-25 M105,{yt} l25,-25 m0,25 l-25,-25 M140,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(Some(35.0), Some(yt - 40.0), Some(165.0), None);
        }
        Echelon::ArmyGroupFront => {
            elems.push(se!(format!(
                "M17.5,{yt} l25,-25 m0,25 l-25,-25 M52.5,{yt} l25,-25 m0,25 l-25,-25 M87.5,{yt} l25,-25 m0,25 l-25,-25 M122.5,{yt} l25,-25 m0,25 l-25,-25 M157.5,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(Some(17.5), Some(yt - 40.0), Some(182.5), None);
        }
        Echelon::RegionTheater => {
            elems.push(se!(format!(
                "M0,{yt} l25,-25 m0,25 l-25,-25 M35,{yt} l25,-25 m0,25 l-25,-25 M70,{yt} l25,-25 m0,25 l-25,-25 M105,{yt} l25,-25 m0,25 l-25,-25 M140,{yt} l25,-25 m0,25 l-25,-25 M175,{yt} l25,-25 m0,25 l-25,-25",
                yt = yt - 10.0
            )));
            bbox.merge_opt(Some(0.0), Some(yt - 40.0), Some(200.0), None);
        }
        Echelon::Command => {
            elems.push(se!(format!(
                "M70,{yt} l25,0 m-12.5,12.5 l0,-25 M105,{yt} l25,0 m-12.5,12.5 l0,-25",
                yt = yt - 22.5
            )));
            bbox.merge_opt(Some(70.0), Some(yt - 40.0), Some(130.0), None);
        }
    }
}

pub fn push_mobility(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    mob: Mobility,
    gb: &BBox,
    col: &str,
    sw: f64,
) {
    if col.is_empty() {
        return;
    }
    let yb = gb.y2;

    macro_rules! se {
        ($d:expr) => {{
            let mut e = Elem::path_dyn($d);
            e.fill = Some("");
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            e
        }};
    }
    macro_rules! ci {
        ($cx:expr, $cy:expr, $r:expr) => {{
            let mut e = Elem::circle($cx, $cy, $r);
            e.fill = Some("");
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            e
        }};
    }

    match mob {
        Mobility::WheeledLimited => {
            elems.push(se!(format!("M 53,{} l 94,0", yb + 1.0)));
            elems.push(ci!(58.0, yb + 8.0, 8.0));
            elems.push(ci!(142.0, yb + 8.0, 8.0));
            bbox.merge_opt(None, None, None, Some(yb + 16.0));
        }
        Mobility::WheeledCrossCountry => {
            elems.push(se!(format!("M 53,{} l 94,0", yb + 1.0)));
            for cx in [58.0, 100.0, 142.0] {
                elems.push(ci!(cx, yb + 8.0, 8.0));
            }
            bbox.merge_opt(None, None, None, Some(yb + 16.0));
        }
        Mobility::Tracked => {
            elems.push(se!(format!(
                "M 53,{y} l 100,0 c15,0 15,15 0,15 l -100,0 c-15,0 -15,-15 0,-15",
                y = yb + 1.0
            )));
            bbox.merge_opt(Some(42.0), None, Some(168.0), Some(yb + 18.0));
        }
        Mobility::WheeledAndTracked => {
            elems.push(ci!(58.0, yb + 8.0, 8.0));
            elems.push(se!(format!(
                "M 83,{y} l 70,0 c15,0 15,15 0,15 l -70,0 c-15,0 -15,-15 0,-15",
                y = yb + 1.0
            )));
            bbox.merge_opt(None, None, Some(168.0), Some(yb + 16.0));
        }
        Mobility::Towed => {
            elems.push(se!(format!("M 63,{} l 74,0", yb + 1.0)));
            elems.push(ci!(58.0, yb + 3.0, 8.0));
            elems.push(ci!(142.0, yb + 3.0, 8.0));
            bbox.merge_opt(None, None, None, Some(yb + 10.0));
        }
        Mobility::Rail => {
            elems.push(se!(format!("M 53,{} l 96,0", yb + 1.0)));
            for cx in [58.0, 73.0, 127.0, 142.0] {
                elems.push(ci!(cx, yb + 8.0, 8.0));
            }
            bbox.merge_opt(None, None, None, Some(yb + 16.0));
        }
        Mobility::OverSnow => {
            elems.push(se!(format!("M 50,{} l10,10 90,0", yb - 9.0)));
            bbox.merge_opt(None, None, None, Some(yb + 9.0));
        }
        Mobility::Sled => {
            elems.push(se!(format!(
                "M 145,{y} c15,0 15,15 0,15 l -90,0 c-15,0 -15,-15 0,-15",
                y = yb - 12.0
            )));
            bbox.merge_opt(Some(42.0), None, Some(168.0), Some(yb + 15.0));
        }
        Mobility::PackAnimals => {
            elems.push(se!(format!(
                "M 80,{y} l 10,-20 10,20 10,-20 10,20",
                y = yb + 20.0
            )));
            bbox.merge_opt(None, None, None, Some(yb + 20.0));
        }
        Mobility::Barge => {
            elems.push(se!(format!(
                "M 50,{y} l 100,0 c0,10 -100,10 -100,0",
                y = yb + 1.0
            )));
            bbox.merge_opt(None, None, None, Some(yb + 10.0));
        }
        Mobility::Amphibious => {
            elems.push(se!(format!(
                "M 65,{y} c 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0 0,10 10,10 10,0 0,-10 10,-10 10,0",
                y = yb + 10.0
            )));
            bbox.merge_opt(None, None, None, Some(yb + 20.0));
        }
        Mobility::ShortTowedArray => {
            let mut e = Elem::path_dyn(format!(
                "M 50,{y5} l 100,0 M50,{y0} l10,0 0,10 -10,0 z M150,{y0} l-10,0 0,10 10,0 z M100,{y0} l5,5 -5,5 -5,-5 z",
                y5 = yb + 5.0,
                y0 = yb
            ));
            e.fill_dyn = Some(col.into());
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            elems.push(e);
            bbox.merge_opt(None, None, None, Some(yb + 10.0));
        }
        Mobility::LongTowedArray => {
            let mut e = Elem::path_dyn(format!(
                "M 50,{y5} l 100,0 M50,{y0} l10,0 0,10 -10,0 z M150,{y0} l-10,0 0,10 10,0 z M105,{y0} l-10,0 0,10 10,0 z M75,{y0} l5,5 -5,5 -5,-5 z M125,{y0} l5,5 -5,5 -5,-5 z",
                y5 = yb + 5.0,
                y0 = yb
            ));
            e.fill_dyn = Some(col.into());
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw);
            elems.push(e);
            bbox.merge_opt(None, None, None, Some(yb + 10.0));
        }
    }
}

pub fn push_condition(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    cond: Condition,
    gb: &BBox,
    col: &str,
    sw: f64,
    fill: bool,
    use_bar: bool,
    has_mob: bool,
) {
    if fill && use_bar {
        let bar_col = match cond {
            Condition::FullyCapable => "rgb(0,255,0)",
            Condition::Damaged => "rgb(255,255,0)",
            Condition::Destroyed => "rgb(255,0,0)",
            Condition::FullToCapacity => "rgb(0,180,240)",
        };
        let y2 = gb.y2 + if has_mob { 25.0 } else { 5.0 };
        let mut e = Elem::path_dyn(format!(
            "M{},{} l{},0 0,25 -{},0 z",
            gb.x1,
            y2,
            gb.width(),
            gb.width()
        ));
        e.fill_dyn = Some(bar_col.into());
        e.stroke = Some(col.into());
        e.stroke_width = Some(sw);
        elems.push(e);
        bbox.merge_opt(None, None, None, Some(y2 + 25.0));
    } else {
        if matches!(cond, Condition::Damaged | Condition::Destroyed) {
            let mut e = Elem::path("M150,20 L50,180");
            e.fill = Some("");
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw * 2.0);
            elems.push(e);
            bbox.merge_opt(None, Some(20.0), None, Some(180.0));
        }
        if cond == Condition::Destroyed {
            let mut e = Elem::path("M50,20 L150,180");
            e.fill = Some("");
            e.stroke = Some(col.into());
            e.stroke_width = Some(sw * 2.0);
            elems.push(e);
        }
    }
}
