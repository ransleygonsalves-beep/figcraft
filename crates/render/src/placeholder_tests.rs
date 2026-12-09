//! A picture still on its way from a team server (a stub) shows as a soft grey, not as nothing.

use super::*;
use figcraft_color::{ImageScaleMode, Paint};
use figcraft_doc::{ImageData, NodeKind};

#[test]
fn a_picture_still_loading_shows_a_soft_grey_where_none_shows_nothing() {
    let key = "a".repeat(64);
    let draw = |images: Option<ImageData>| {
        let mut d = Document::new("t");
        let p = d.first_page().unwrap();
        let r = d.create(p, NodeKind::Rectangle, "Photo", 0.0, 0.0, 40.0, 40.0).unwrap();
        d.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
        if let Some(img) = images {
            d.images.insert(key.clone(), img);
        }
        let v = View { origin: (0.0, 0.0), scale: 1.0, width: 40, height: 40 };
        let pm = render_view_single(&d, p, &v, &Options::default()).unwrap();
        pm.pixel(20, 20).unwrap()
    };
    let (loading, none) = (draw(Some(ImageData::stub(40, 40))), draw(None));
    assert!(loading.red() < none.red(), "the space shows over the page: {loading:?} vs {none:?}");
    assert!(none.red() - loading.red() < 64, "softly, not as a solid block");
    assert!(loading.red() == loading.green() && loading.green() == loading.blue(), "in grey");
}
