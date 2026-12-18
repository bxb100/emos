//! Style catalog and typography specifications for all 16 cover designs.

/// Mint accent color shared by the classic and extra styles.
pub const MINT: [u8; 3] = [88, 221, 163];

/// Typography configuration for a cover style (1080p reference coordinates).
#[derive(Debug, Clone, Copy)]
pub struct TypeSpec {
    pub main_font: &'static str,
    pub main_font_latin: &'static str,
    pub sub_font: &'static str,
    pub main_size: f32,
    pub sub_size: f32,
    pub main_tracking: f32,
    pub main_tracking_latin: f32,
    pub sub_tracking: f32,
    pub spacing: f32,
    pub line_height: f32,
    pub sub_line_gap: f32,
    pub offset_y: f32,
    pub main_upper: bool,
    pub sub_upper: bool,
}

impl TypeSpec {
    const fn new(
        main_font: &'static str,
        main_font_latin: &'static str,
        sub_font: &'static str,
        main_size: f32,
        sub_size: f32,
    ) -> Self {
        Self {
            main_font,
            main_font_latin,
            sub_font,
            main_size,
            sub_size,
            main_tracking: 0.0,
            main_tracking_latin: 0.0,
            sub_tracking: 0.01,
            spacing: 30.0,
            line_height: 1.08,
            sub_line_gap: 12.0,
            offset_y: 0.0,
            main_upper: false,
            sub_upper: false,
        }
    }

    const fn with_tracking(
        mut self,
        main_tracking: f32,
        main_tracking_latin: f32,
        sub_tracking: f32,
    ) -> Self {
        self.main_tracking = main_tracking;
        self.main_tracking_latin = main_tracking_latin;
        self.sub_tracking = sub_tracking;
        self
    }

    const fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }

    const fn with_sub_upper(mut self, sub_upper: bool) -> Self {
        self.sub_upper = sub_upper;
        self
    }
}

/// Metadata and layout settings for a single cover style.
#[derive(Debug, Clone, Copy)]
pub struct StyleInfo {
    pub index: u8,
    pub name: &'static str,
    pub desc: &'static str,
    pub motion: &'static str,
    pub slots: usize,
    pub poster: bool,
    pub accent: Option<[u8; 3]>,
    pub ty: TypeSpec,
    pub display: Option<&'static str>,
}

/// Registry of all 16 supported cover styles (1-indexed).
pub const STYLE_CATALOG: [StyleInfo; 16] = [
    StyleInfo {
        index: 1,
        name: "序幕",
        desc: "满屏竖幅画廊，一幅展开，标题和标签落在展开的画面里",
        motion: "画幅舒展换位，标题淡出再升起",
        slots: 6,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 192.0, 60.0)
            .with_tracking(0.01, -0.02, 0.01)
            .with_spacing(34.0),
        display: None,
    },
    StyleInfo {
        index: 2,
        name: "巨幕",
        desc: "满幅大图配粗宋体片名，角落的玻璃小窗预告下一张",
        motion: "镜头推近叠化，小窗上滑换片",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("serifblack", "dmserif", "intersemi", 240.0, 60.0)
            .with_tracking(0.03, -0.005, 0.01)
            .with_spacing(40.0),
        display: None,
    },
    StyleInfo {
        index: 3,
        name: "404",
        desc: "黑底上巨大的 404 透出一整幅图，主副标题清楚地写在下面",
        motion: "一阵信号不良的闪烁后变成完整大图，再闪回下一张的 404",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 150.0, 58.0)
            .with_tracking(0.02, -0.02, 0.04)
            .with_spacing(22.0),
        display: Some("interblack"),
    },
    StyleInfo {
        index: 4,
        name: "预告",
        desc: "右侧平行四边形的大图，左下角一排同样斜度的细刻度和编号",
        motion: "斜切成条错开滑入，刻度点亮下一根",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 250.0, 60.0)
            .with_tracking(0.01, -0.02, 0.01)
            .with_spacing(38.0),
        display: None,
    },
    StyleInfo {
        index: 5,
        name: "环幕",
        desc: "站在弧形巨幕中间，两侧画面朝你包过来，标题居中",
        motion: "整圈弧幕平稳转动",
        slots: 6,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowheavy", "interblack", "intersemi", 214.0, 60.0)
            .with_tracking(0.02, -0.025, 0.01)
            .with_spacing(30.0),
        display: None,
    },
    StyleInfo {
        index: 6,
        name: "景深",
        desc: "大卡后面层层后退的卡片，标题落在最前面一张上",
        motion: "前卡飞向镜头，后卡依次上前",
        slots: 5,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 186.0, 60.0)
            .with_tracking(0.01, -0.02, 0.01)
            .with_spacing(30.0),
        display: None,
    },
    StyleInfo {
        index: 7,
        name: "详情",
        desc: "虚化背景上的预告大卡，右侧标题和播放键，下方露出同系列",
        motion: "缩略图放大成主卡，其余左移补位",
        slots: 6,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 186.0, 60.0)
            .with_tracking(0.01, -0.02, 0.01)
            .with_spacing(30.0),
        display: None,
    },
    StyleInfo {
        index: 8,
        name: "扇面",
        desc: "海报沿大圆弧排成扇形，粗宋体标题居中在上方",
        motion: "扇面转动一格，带一点回弹",
        slots: 8,
        poster: true,
        accent: Some(MINT),
        ty: TypeSpec::new("serifblack", "dmserif", "intersemi", 196.0, 58.0)
            .with_tracking(0.03, -0.005, 0.01)
            .with_spacing(18.0),
        display: None,
    },
    StyleInfo {
        index: 9,
        name: "百叶",
        desc: "海报三色调印在立体百叶窗上，片名在左，完整海报在右",
        motion: "整幅画面像百叶窗一样逐条翻面",
        slots: 3,
        poster: true,
        accent: None,
        ty: TypeSpec::new("glowheavy", "interblack", "intersemi", 220.0, 56.0)
            .with_tracking(0.02, -0.025, 0.16)
            .with_spacing(34.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 10,
        name: "对开",
        desc: "整幅海报在左，右边是取自海报的色块和片名，前后两张颜色不重样",
        motion: "新海报从上往下切入，色块带着片名从下往上升起",
        slots: 3,
        poster: true,
        accent: None,
        ty: TypeSpec::new("glowheavy", "interblack", "intersemi", 256.0, 56.0)
            .with_tracking(0.02, -0.025, 0.16)
            .with_spacing(40.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 11,
        name: "月洞",
        desc: "深色墙上开一扇顶天的大拱龛，整幅海报装在卡纸里，片名刻在右侧墙上",
        motion: "旧画顺着龛口滑上去，下一幅从下面推上来，墙的颜色跟着换",
        slots: 3,
        poster: true,
        accent: None,
        ty: TypeSpec::new("serifblack", "dmserif", "intersemi", 228.0, 56.0)
            .with_tracking(0.02, -0.025, 0.16)
            .with_spacing(32.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 12,
        name: "展墙",
        desc: "纸墙上一块说明板写着竖排片名，横杆上挂着一排大小不一的画",
        motion: "整排挂画缓缓向左滑过，一幅接一幅从板后出来",
        slots: 3,
        poster: true,
        accent: None,
        ty: TypeSpec::new("serifblack", "dmserif", "intersemi", 236.0, 54.0)
            .with_tracking(0.02, -0.025, 0.16)
            .with_spacing(30.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 13,
        name: "焦距",
        desc: "现代微单取景器构图：纤细四角对焦括号、中心留空十字准星、曝光标尺与镜头参数",
        motion: "半按快门绿框合焦锁定，上下暗钛双帘快门 2.6× 疾速中缝合拢闪拍切出新画",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowbold", "interbold", "intersemi", 206.0, 58.0)
            .with_tracking(0.02, -0.02, 0.12)
            .with_spacing(28.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 14,
        name: "叠影",
        desc: "美术馆典藏展墙光影与渐层粗宋体，右侧三张精装棱边海报错层悬浮带景深微光",
        motion: "前卡向右上方弧线飞旋钻回牌底，后方海报弹性扶正迎光扫过镜面高光",
        slots: 3,
        poster: true,
        accent: None,
        ty: TypeSpec::new("serifblack", "dmserif", "intersemi", 228.0, 56.0)
            .with_tracking(0.03, -0.01, 0.14)
            .with_spacing(32.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 15,
        name: "胶卷",
        desc: "大斜角 35mm 电影胶片带斜贯画布，镂空透光齿孔映出暗房彩色流光",
        motion: "整条胶片带连同齿孔疾速斜向过片，带运动拖影与抓片回弹",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("glowheavy", "interblack", "intersemi", 204.0, 56.0)
            .with_tracking(0.02, -0.02, 0.14)
            .with_spacing(24.0)
            .with_sub_upper(true),
        display: None,
    },
    StyleInfo {
        index: 16,
        name: "窥视",
        desc: "暗红血脉缠绕的漆黑深渊中央，一只巨眼透视片库剧照，底部为枯骨白指甲划刻渗血片名与高对比骨绯副标",
        motion: "血脉脉动蔓延，巨眼闭合成猩红血缝切出新画再骤然睁开",
        slots: 4,
        poster: false,
        accent: Some(MINT),
        ty: TypeSpec::new("serifblack", "dmserif", "interbold", 184.0, 54.0)
            .with_tracking(0.06, 0.02, 0.22)
            .with_spacing(18.0)
            .with_sub_upper(true),
        display: None,
    },
];

/// Look up a style by 1-based index, defaulting to style 1 when out of range.
pub fn style_info(index: u8) -> &'static StyleInfo {
    STYLE_CATALOG
        .iter()
        .find(|item| item.index == index)
        .unwrap_or(&STYLE_CATALOG[0])
}

/// Apply global font scaling to a `TypeSpec`.
pub fn apply_scale(spec: TypeSpec, scale: f32) -> TypeSpec {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    TypeSpec {
        main_size: spec.main_size * s,
        sub_size: spec.sub_size * s,
        spacing: spec.spacing * s,
        sub_line_gap: spec.sub_line_gap * s,
        ..spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_styles_with_unique_indices() {
        assert_eq!(STYLE_CATALOG.len(), 16);
        let indices: Vec<u8> = STYLE_CATALOG.iter().map(|s| s.index).collect();
        assert_eq!(indices, (1..=16).collect::<Vec<_>>());
    }

    #[test]
    fn style_info_defaults_to_first_style() {
        assert_eq!(style_info(8).name, "扇面");
        assert_eq!(style_info(99).index, 1);
    }
}
