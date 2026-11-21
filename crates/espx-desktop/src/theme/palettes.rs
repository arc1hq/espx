use super::{color, Appearance, StatusColors, Theme, ThemeColors, SERIES};
use gpui::Hsla;

pub fn stone(appearance: Appearance) -> Theme {
    match appearance {
        Appearance::Light => stone_light(),
        Appearance::Dark => stone_dark(),
    }
}

fn stone_light() -> Theme {
    Theme {
        name: "Stone".into(),
        appearance: Appearance::Light,
        colors: ThemeColors {
            background: color(0xf1f0_edff),
            surface: color(0xffff_ffff),
            surface_subtle: color(0xf8f7_f5ff),
            element_background: color(0xf3f2_efff),
            ghost_element_hover: color(0x1f1e_1b0d),
            ghost_element_selected: color(0x1f1e_1b16),
            border: color(0xebe9_e5ff),
            border_strong: color(0xdad7_d1ff),
            border_chrome: color(0x1f1e_1b21),
            border_focused: color(0x4f5b_d5bf),
            text: color(0x1f1e_1bff),
            text_muted: color(0x5f5d_57ff),
            text_placeholder: color(0x8b87_7eff),
            text_disabled: color(0xc8c5_beff),
            text_accent: color(0x4f5b_d5ff),
            text_inverse: color(0xffff_ffff),
            chrome_text: color(0x1f1e_1bff),
            chrome_text_muted: color(0x5f5d_57ff),
            chrome_text_placeholder: color(0x8b87_7eff),
            accent_background: color(0x4f5b_d514),
            scrim: color(0xfafa_fba6),
            status_bar_background: color(0xf8f7_f5ff),
            series: series(Appearance::Light),
        },
        status: StatusColors {
            success: color(0x147b_4cff),
            success_background: color(0x1a9e_6214),
            warning: color(0x9a5d_00ff),
            warning_background: color(0xd68c_141a),
            error: color(0xcf25_2cff),
            error_background: color(0xdc3d_430f),
        },
    }
}

fn stone_dark() -> Theme {
    Theme {
        name: "Stone".into(),
        appearance: Appearance::Dark,
        colors: ThemeColors {
            background: color(0x1b1b_1eff),
            surface: color(0x2323_26ff),
            surface_subtle: color(0x2828_2cff),
            element_background: color(0x2e2e_33ff),
            ghost_element_hover: color(0xffff_ff0d),
            ghost_element_selected: color(0xffff_ff1a),
            border: color(0x3333_38ff),
            border_strong: color(0x4545_4cff),
            border_chrome: color(0xffff_ff1f),
            border_focused: color(0x969e_ff94),
            text: color(0xeded_f0ff),
            text_muted: color(0xa3a3_adff),
            text_placeholder: color(0x7979_83ff),
            text_disabled: color(0x4f4f_57ff),
            text_accent: color(0x969e_ffff),
            text_inverse: color(0x1b1b_1eff),
            chrome_text: color(0xeded_f0ff),
            chrome_text_muted: color(0xa3a3_adff),
            chrome_text_placeholder: color(0x6f6f_79ff),
            accent_background: color(0x969e_ff1f),
            scrim: color(0x0000_0073),
            status_bar_background: color(0x1f1f_22ff),
            series: series(Appearance::Dark),
        },
        status: StatusColors {
            success: color(0x3ec4_86ff),
            success_background: color(0x3ec4_861f),
            warning: color(0xe0a0_30ff),
            warning_background: color(0xe0a0_301f),
            error: color(0xf16e_73ff),
            error_background: color(0xf068_6d1a),
        },
    }
}

fn fern_light() -> Theme {
    Theme {
        name: "Fern".into(),
        appearance: Appearance::Light,
        colors: ThemeColors {
            background: color(0xeef1_ecff),
            surface: color(0xfdfd_fdff),
            surface_subtle: color(0xf7f8_f6ff),
            element_background: color(0xf1f4_f0ff),
            ghost_element_hover: color(0x1d21_1a0d),
            ghost_element_selected: color(0x1d21_1a16),
            border: color(0xe6ea_e3ff),
            border_strong: color(0xd6dd_d2ff),
            border_chrome: color(0x1d21_1a21),
            border_focused: color(0x1474_6ebf),
            text: color(0x1d21_1aff),
            text_muted: color(0x5d6d_52ff),
            text_placeholder: color(0x7c8d_71ff),
            text_disabled: color(0xc8cf_c3ff),
            text_accent: color(0x1474_6eff),
            text_inverse: color(0xfdfd_fdff),
            chrome_text: color(0x1d21_1aff),
            chrome_text_muted: color(0x5665_4cff),
            chrome_text_placeholder: color(0x7c8d_71ff),
            accent_background: color(0x1474_6e14),
            scrim: color(0xfafb_f9a6),
            status_bar_background: color(0xf7f8_f6ff),
            series: series(Appearance::Light),
        },
        status: StatusColors {
            success: color(0x1a7b_3aff),
            success_background: color(0x1a7b_3a17),
            warning: color(0x9c5c_08ff),
            warning_background: color(0x9c5c_0817),
            error: color(0xc82e_23ff),
            error_background: color(0xc82e_2317),
        },
    }
}

fn fern_dark() -> Theme {
    Theme {
        name: "Fern".into(),
        appearance: Appearance::Dark,
        colors: ThemeColors {
            background: color(0x181c_17ff),
            surface: color(0x1f24_1eff),
            surface_subtle: color(0x242a_22ff),
            element_background: color(0x2c34_2aff),
            ghost_element_hover: color(0xffff_ff0d),
            ghost_element_selected: color(0xffff_ff1a),
            border: color(0x3038_2eff),
            border_strong: color(0x414d_3fff),
            border_chrome: color(0xffff_ff1f),
            border_focused: color(0x35b7_a696),
            text: color(0xeeef_edff),
            text_muted: color(0x99a9_96ff),
            text_placeholder: color(0x7282_6fff),
            text_disabled: color(0x4d58_4bff),
            text_accent: color(0x35b7_a6ff),
            text_inverse: color(0x181c_17ff),
            chrome_text: color(0xeeef_edff),
            chrome_text_muted: color(0x8fa1_8cff),
            chrome_text_placeholder: color(0x6270_5fff),
            accent_background: color(0x35b7_a621),
            scrim: color(0x0000_0073),
            status_bar_background: color(0x1b20_1aff),
            series: series(Appearance::Dark),
        },
        status: StatusColors {
            success: color(0x3bb2_5fff),
            success_background: color(0x3bb2_5f21),
            warning: color(0xcd93_1dff),
            warning_background: color(0xcd93_1d21),
            error: color(0xef78_70ff),
            error_background: color(0xef78_7021),
        },
    }
}

fn graphite_light() -> Theme {
    Theme {
        name: "Graphite".into(),
        appearance: Appearance::Light,
        colors: ThemeColors {
            background: color(0xeded_edff),
            surface: color(0xffff_ffff),
            surface_subtle: color(0xf9f9_f9ff),
            element_background: color(0xf1f1_f1ff),
            ghost_element_hover: color(0x0a0a_0a0d),
            ghost_element_selected: color(0x0a0a_0a16),
            border: color(0xe0e0_e0ff),
            border_strong: color(0xcccc_ccff),
            border_chrome: color(0x0a0a_0a21),
            border_focused: color(0x1859_f3ba),
            text: color(0x0a0a_0aff),
            text_muted: color(0x4c4c_4cff),
            text_placeholder: color(0x6969_69ff),
            text_disabled: color(0xb8b8_b8ff),
            text_accent: color(0x1859_f3ff),
            text_inverse: color(0xffff_ffff),
            chrome_text: color(0x0a0a_0aff),
            chrome_text_muted: color(0x4242_42ff),
            chrome_text_placeholder: color(0x6969_69ff),
            accent_background: color(0x1859_f314),
            scrim: color(0xfafa_faa6),
            status_bar_background: color(0xf9f9_f9ff),
            series: series(Appearance::Light),
        },
        status: StatusColors {
            success: color(0x067a_40ff),
            success_background: color(0x067a_4017),
            warning: color(0xa653_00ff),
            warning_background: color(0xa653_0017),
            error: color(0xd217_17ff),
            error_background: color(0xd217_1717),
        },
    }
}

fn graphite_dark() -> Theme {
    Theme {
        name: "Graphite".into(),
        appearance: Appearance::Dark,
        colors: ThemeColors {
            background: color(0x0a0a_0aff),
            surface: color(0x1212_12ff),
            surface_subtle: color(0x1717_17ff),
            element_background: color(0x2121_21ff),
            ghost_element_hover: color(0xffff_ff0d),
            ghost_element_selected: color(0xffff_ff1a),
            border: color(0x2b2b_2bff),
            border_strong: color(0x4242_42ff),
            border_chrome: color(0xffff_ff1f),
            border_focused: color(0x4093_ffa1),
            text: color(0xfafa_faff),
            text_muted: color(0xb7b7_b7ff),
            text_placeholder: color(0x8a8a_8aff),
            text_disabled: color(0x5c5c_5cff),
            text_accent: color(0x4093_ffff),
            text_inverse: color(0x0a0a_0aff),
            chrome_text: color(0xfafa_faff),
            chrome_text_muted: color(0xafaf_afff),
            chrome_text_placeholder: color(0x7c7c_7cff),
            accent_background: color(0x4093_ff21),
            scrim: color(0x0000_0073),
            status_bar_background: color(0x0e0e_0eff),
            series: series(Appearance::Dark),
        },
        status: StatusColors {
            success: color(0x1da4_60ff),
            success_background: color(0x1da4_6021),
            warning: color(0xbf83_0aff),
            warning_background: color(0xbf83_0a21),
            error: color(0xf64b_4bff),
            error_background: color(0xf64b_4b21),
        },
    }
}

fn heather_light() -> Theme {
    Theme {
        name: "Heather".into(),
        appearance: Appearance::Light,
        colors: ThemeColors {
            background: color(0xf2f0_f2ff),
            surface: color(0xfefe_feff),
            surface_subtle: color(0xf9f8_f9ff),
            element_background: color(0xf4f2_f4ff),
            ghost_element_hover: color(0x201b_200d),
            ghost_element_selected: color(0x201b_2016),
            border: color(0xebe7_ebff),
            border_strong: color(0xded6_deff),
            border_chrome: color(0x201b_2021),
            border_focused: color(0xbb2c_7db5),
            text: color(0x201b_20ff),
            text_muted: color(0x7761_77ff),
            text_placeholder: color(0x9582_95ff),
            text_disabled: color(0xcec5_ceff),
            text_accent: color(0xbb2c_7dff),
            text_inverse: color(0xfefe_feff),
            chrome_text: color(0x201b_20ff),
            chrome_text_muted: color(0x6e5a_6eff),
            chrome_text_placeholder: color(0x9582_95ff),
            accent_background: color(0xbb2c_7d14),
            scrim: color(0xfaf9_faa6),
            status_bar_background: color(0xf9f8_f9ff),
            series: series(Appearance::Light),
        },
        status: StatusColors {
            success: color(0x1d7a_55ff),
            success_background: color(0x1d7a_5517),
            warning: color(0xa259_07ff),
            warning_background: color(0xa259_0717),
            error: color(0xce22_33ff),
            error_background: color(0xce22_3317),
        },
    }
}

fn heather_dark() -> Theme {
    Theme {
        name: "Heather".into(),
        appearance: Appearance::Dark,
        colors: ThemeColors {
            background: color(0x1c18_1eff),
            surface: color(0x241e_27ff),
            surface_subtle: color(0x2a23_2cff),
            element_background: color(0x332b_36ff),
            ghost_element_hover: color(0xffff_ff0d),
            ghost_element_selected: color(0xffff_ff1a),
            border: color(0x372e_3bff),
            border_strong: color(0x4c3f_50ff),
            border_chrome: color(0xffff_ff1f),
            border_focused: color(0xe87d_c499),
            text: color(0xefed_f0ff),
            text_muted: color(0xac9c_b1ff),
            text_placeholder: color(0x8573_8bff),
            text_disabled: color(0x564a_59ff),
            text_accent: color(0xe87d_c4ff),
            text_inverse: color(0x1c18_1eff),
            chrome_text: color(0xefed_f0ff),
            chrome_text_muted: color(0xa695_abff),
            chrome_text_placeholder: color(0x7565_7aff),
            accent_background: color(0xe87d_c421),
            scrim: color(0x0000_0073),
            status_bar_background: color(0x201b_22ff),
            series: series(Appearance::Dark),
        },
        status: StatusColors {
            success: color(0x3aad_7fff),
            success_background: color(0x3aad_7f21),
            warning: color(0xd48a_1aff),
            warning_background: color(0xd48a_1a21),
            error: color(0xf06c_79ff),
            error_background: color(0xf06c_7921),
        },
    }
}

fn tide_light() -> Theme {
    Theme {
        name: "Tide".into(),
        appearance: Appearance::Light,
        colors: ThemeColors {
            background: color(0xecef_f3ff),
            surface: color(0xfefe_feff),
            surface_subtle: color(0xf7f8_faff),
            element_background: color(0xf0f3_f5ff),
            ghost_element_hover: color(0x181d_230d),
            ghost_element_selected: color(0x181d_2316),
            border: color(0xe3e8_edff),
            border_strong: color(0xd0d8_e1ff),
            border_chrome: color(0x181d_2321),
            border_focused: color(0x136b_aebf),
            text: color(0x181d_23ff),
            text_muted: color(0x546a_83ff),
            text_placeholder: color(0x7588_9eff),
            text_disabled: color(0xc0c9_d3ff),
            text_accent: color(0x136b_aeff),
            text_inverse: color(0xfefe_feff),
            chrome_text: color(0x181d_23ff),
            chrome_text_muted: color(0x4d61_79ff),
            chrome_text_placeholder: color(0x7588_9eff),
            accent_background: color(0x136b_ae14),
            scrim: color(0xf9fa_fba6),
            status_bar_background: color(0xf7f8_faff),
            series: series(Appearance::Light),
        },
        status: StatusColors {
            success: color(0x167a_4bff),
            success_background: color(0x167a_4b17),
            warning: color(0x995d_04ff),
            warning_background: color(0x995d_0417),
            error: color(0xcf22_28ff),
            error_background: color(0xcf22_2817),
        },
    }
}

fn tide_dark() -> Theme {
    Theme {
        name: "Tide".into(),
        appearance: Appearance::Dark,
        colors: ThemeColors {
            background: color(0x1217_21ff),
            surface: color(0x171e_2bff),
            surface_subtle: color(0x1b23_32ff),
            element_background: color(0x212b_3dff),
            ghost_element_hover: color(0xffff_ff0d),
            ghost_element_selected: color(0xffff_ff1a),
            border: color(0x242f_42ff),
            border_strong: color(0x3141_5bff),
            border_chrome: color(0xffff_ff1f),
            border_focused: color(0x1ea8_ed99),
            text: color(0xebee_f1ff),
            text_muted: color(0x8da0_c1ff),
            text_placeholder: color(0x6077_9dff),
            text_disabled: color(0x3e4c_65ff),
            text_accent: color(0x1ea8_edff),
            text_inverse: color(0x1217_21ff),
            chrome_text: color(0xebee_f1ff),
            chrome_text_muted: color(0x8498_bdff),
            chrome_text_placeholder: color(0x566a_8cff),
            accent_background: color(0x1ea8_ed21),
            scrim: color(0x0000_0073),
            status_bar_background: color(0x151b_26ff),
            series: series(Appearance::Dark),
        },
        status: StatusColors {
            success: color(0x32ad_74ff),
            success_background: color(0x32ad_7421),
            warning: color(0xcc8a_17ff),
            warning_background: color(0xcc8a_1721),
            error: color(0xf265_69ff),
            error_background: color(0xf265_6921),
        },
    }
}

fn series(appearance: Appearance) -> [Hsla; SERIES] {
    let hexes = match appearance {
        Appearance::Light => [
            0x2a78_d6ff,
            0xe060_2cff,
            0x199e_70ff,
            0xc985_00ff,
            0xd551_81ff,
            0x0083_00ff,
        ],
        Appearance::Dark => [
            0x3987_e5ff,
            0xd959_26ff,
            0x199e_70ff,
            0xc985_00ff,
            0xd551_81ff,
            0x0ca3_0cff,
        ],
    };
    hexes.map(color)
}

pub fn built_in() -> Vec<Theme> {
    vec![
        stone_light(),
        stone_dark(),
        fern_light(),
        fern_dark(),
        graphite_light(),
        graphite_dark(),
        heather_light(),
        heather_dark(),
        tide_light(),
        tide_dark(),
    ]
}
