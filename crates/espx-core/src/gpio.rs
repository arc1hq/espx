use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutSel {
    pub signal_bits: u32,
    pub enable_from_register: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InSel {
    pub pin_bits: u32,
    pub routed: u32,
}

#[derive(Debug)]
pub struct GpioMap {
    pub chip: &'static str,
    pub pins: u8,
    pub absent: &'static [u8],
    pub io_mux: u64,
    pub gpio: u64,
    pub out: [u64; 2],
    pub enable: [u64; 2],
    pub input: [u64; 2],
    pub in_sel: u64,
    pub out_sel: u64,
    pub in_signals: u16,
    pub gpio_signal: u16,
    pub gpio_function: u32,
    pub out_bits: OutSel,
    pub in_bits: InSel,
    pub functions: &'static [(u8, u32, &'static str)],
    pub fixed: &'static [(u8, &'static str)],
    pub inputs: &'static [(u16, &'static str)],
    pub outputs: &'static [(u16, &'static str)],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct PinState {
    pub gpio: u8,
    pub level: bool,
    pub direction: PinDirection,
    pub driven: bool,
    pub function: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub pad: Pad,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    pub io_mux_word: u32,
    pub out_sel_word: u32,
}

impl PinState {
    pub fn is_output(&self) -> bool {
        self.direction == PinDirection::Output
    }

    pub fn shown_level(&self) -> bool {
        if self.is_output() && !self.pad.input_enabled {
            self.driven
        } else {
            self.level
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinDirection {
    Input,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pull {
    None,
    Up,
    Down,
    Both,
}

impl Pull {
    fn of(up: bool, down: bool) -> Pull {
        match (up, down) {
            (true, true) => Pull::Both,
            (true, false) => Pull::Up,
            (false, true) => Pull::Down,
            (false, false) => Pull::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pull::None => "none",
            Pull::Up => "pull-up",
            Pull::Down => "pull-down",
            Pull::Both => "pull-up and pull-down",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Pad {
    pub pull: Pull,
    pub input_enabled: bool,
    pub drive: u32,
}

fn word(words: &BTreeMap<u64, u32>, address: u64) -> u32 {
    words.get(&address).copied().unwrap_or_default()
}

const IO_MUX_PAGE: u64 = 0x1000;
const MCU_SEL_SHIFT: u32 = 12;
const MCU_SEL_MASK: u32 = 0x7;
const FUN_WPD: u32 = 1 << 7;
const FUN_WPU: u32 = 1 << 8;
const FUN_IE: u32 = 1 << 9;
const FUN_DRV_SHIFT: u32 = 10;

impl GpioMap {
    pub fn spans(&self) -> Vec<(u64, u64)> {
        let io_mux = (self.io_mux, 1 + u64::from(self.pins));
        let gpio = (self.gpio, (self.out_sel + 4 * u64::from(self.pins)) / 4);
        if self.gpio == self.io_mux + IO_MUX_PAGE {
            vec![(self.io_mux, (self.gpio - self.io_mux) / 4 + gpio.1)]
        } else {
            vec![io_mux, gpio]
        }
    }

    pub fn exists(&self, gpio: u8) -> bool {
        gpio < self.pins && !self.absent.contains(&gpio)
    }

    fn bit(&self, words: &BTreeMap<u64, u32>, registers: [u64; 2], gpio: u8) -> bool {
        let (register, bit) = if gpio < 32 {
            (registers[0], gpio)
        } else {
            (registers[1], gpio - 32)
        };
        word(words, self.gpio + register) >> bit & 1 == 1
    }

    fn output_name(&self, signal: u16) -> Option<&'static str> {
        self.outputs
            .iter()
            .find(|(index, _)| *index == signal)
            .map(|(_, name)| *name)
    }

    fn special(&self, gpio: u8, function: u32) -> Option<&'static str> {
        self.functions
            .iter()
            .find(|(pin, number, _)| *pin == gpio && *number == function)
            .map(|(_, _, name)| *name)
    }

    fn routed(&self, words: &BTreeMap<u64, u32>) -> BTreeMap<u8, Vec<String>> {
        let mut routed: BTreeMap<u8, Vec<String>> = BTreeMap::new();
        for signal in 0..self.in_signals {
            let config = word(words, self.gpio + self.in_sel + 4 * u64::from(signal));
            if config & self.in_bits.routed == 0 {
                continue;
            }
            let Ok(gpio) = u8::try_from(config & self.in_bits.pin_bits) else {
                continue;
            };
            if let Some((_, name)) = self.inputs.iter().find(|(index, _)| *index == signal) {
                routed.entry(gpio).or_default().push((*name).to_string());
            }
        }
        routed
    }

    pub fn pin(&self, words: &BTreeMap<u64, u32>, gpio: u8) -> PinState {
        let inputs = self.routed(words).remove(&gpio).unwrap_or_default();
        self.pin_with(words, gpio, inputs)
    }

    fn pin_with(&self, words: &BTreeMap<u64, u32>, gpio: u8, inputs: Vec<String>) -> PinState {
        let io_mux_word = word(words, self.io_mux + 4 + 4 * u64::from(gpio));
        let out_sel_word = word(words, self.gpio + self.out_sel + 4 * u64::from(gpio));
        let function = io_mux_word >> MCU_SEL_SHIFT & MCU_SEL_MASK;
        let io_mux_special = (function != self.gpio_function)
            .then(|| self.special(gpio, function))
            .flatten();
        let signal_index =
            u16::try_from(out_sel_word & self.out_bits.signal_bits).unwrap_or(u16::MAX);
        let register_enable = out_sel_word & self.out_bits.enable_from_register != 0;
        let signal = (io_mux_special.is_none() && signal_index != self.gpio_signal)
            .then(|| self.output_name(signal_index))
            .flatten()
            .map(str::to_string);
        let enabled = self.bit(words, self.enable, gpio);
        let fixed = self
            .fixed
            .iter()
            .find(|(pin, _)| *pin == gpio)
            .map(|(_, name)| *name);
        let label = fixed
            .or(io_mux_special)
            .map(friendly)
            .or_else(|| signal.as_deref().map(friendly))
            .or_else(|| inputs.first().map(|name| friendly(name)));
        PinState {
            gpio,
            level: self.bit(words, self.input, gpio),
            direction: if enabled || (signal.is_some() && !register_enable) {
                PinDirection::Output
            } else {
                PinDirection::Input
            },
            driven: self.bit(words, self.out, gpio),
            function,
            label,
            pad: Pad {
                pull: Pull::of(io_mux_word & FUN_WPU != 0, io_mux_word & FUN_WPD != 0),
                input_enabled: io_mux_word & FUN_IE != 0,
                drive: io_mux_word >> FUN_DRV_SHIFT & 0x3,
            },
            signal,
            inputs,
            io_mux_word,
            out_sel_word,
        }
    }

    pub fn pins(&self, words: &BTreeMap<u64, u32>) -> Vec<PinState> {
        let mut routed = self.routed(words);
        (0..self.pins)
            .filter(|gpio| self.exists(*gpio))
            .map(|gpio| self.pin_with(words, gpio, routed.remove(&gpio).unwrap_or_default()))
            .collect()
    }
}

pub fn friendly(name: &str) -> String {
    let uart = |rest: &str| match rest {
        "TXD" => Some("TX"),
        "RXD" => Some("RX"),
        "RTS" => Some("RTS"),
        "CTS" => Some("CTS"),
        "DTR" => Some("DTR"),
        "DSR" => Some("DSR"),
        _ => None,
    };
    if let Some(rest) = name.strip_prefix('U') {
        let mut characters = rest.chars();
        if let Some(digit) = characters.next().filter(char::is_ascii_digit) {
            if let Some(line) = uart(characters.as_str()) {
                return format!("UART{digit} {line}");
            }
        }
    }
    if let Some(channel) = name.strip_prefix("LEDC_LS_SIG") {
        return format!("LEDC {channel}");
    }
    if let Some(channel) = name.strip_prefix("RMT_SIG_") {
        return format!("RMT {channel}");
    }
    if let Some(line) = name.strip_prefix("I2CEXT0_") {
        return format!("I2C0 {line}");
    }
    if let Some(line) = name.strip_prefix("I2CEXT1_") {
        return format!("I2C1 {line}");
    }
    if let Some(line) = name.strip_prefix("FSPI") {
        return format!("SPI2 {}", line.to_ascii_uppercase());
    }
    match name {
        "MTMS" => "JTAG TMS".to_string(),
        "MTDI" => "JTAG TDI".to_string(),
        "MTCK" => "JTAG TCK".to_string(),
        "MTDO" => "JTAG TDO".to_string(),
        _ => name.replace('_', " "),
    }
}

pub fn map(chip: &str) -> Option<&'static GpioMap> {
    match chip {
        "esp32c6" => Some(&ESP32C6),
        "esp32s3" => Some(&ESP32S3),
        _ => None,
    }
}

static ESP32C6: GpioMap = GpioMap {
    chip: "esp32c6",
    pins: 31,
    absent: &[],
    io_mux: 0x6009_0000,
    gpio: 0x6009_1000,
    out: [0x04, 0x10],
    enable: [0x20, 0x2c],
    input: [0x3c, 0x40],
    in_sel: 0x154,
    out_sel: 0x554,
    in_signals: 128,
    gpio_signal: 128,
    gpio_function: 1,
    out_bits: OutSel {
        signal_bits: 0xff,
        enable_from_register: 1 << 9,
    },
    in_bits: InSel {
        pin_bits: 0x3f,
        routed: 1 << 7,
    },
    functions: C6_FUNCTIONS,
    fixed: C6_FIXED,
    inputs: C6_INPUTS,
    outputs: C6_OUTPUTS,
};

static ESP32S3: GpioMap = GpioMap {
    chip: "esp32s3",
    pins: 49,
    absent: &[22, 23, 24, 25],
    io_mux: 0x6000_9000,
    gpio: 0x6000_4000,
    out: [0x04, 0x10],
    enable: [0x20, 0x2c],
    input: [0x3c, 0x40],
    in_sel: 0x154,
    out_sel: 0x554,
    in_signals: 256,
    gpio_signal: 256,
    gpio_function: 1,
    out_bits: OutSel {
        signal_bits: 0x1ff,
        enable_from_register: 1 << 10,
    },
    in_bits: InSel {
        pin_bits: 0x3f,
        routed: 1 << 7,
    },
    functions: S3_FUNCTIONS,
    fixed: S3_FIXED,
    inputs: S3_INPUTS,
    outputs: S3_OUTPUTS,
};

#[rustfmt::skip]
const S3_FUNCTIONS: &[(u8, u32, &str)] = &[
    (8, 3, "SUBSPICS1"), (9, 3, "SUBSPIHD"), (9, 4, "FSPIHD"), (10, 2, "FSPIIO4"),
    (10, 3, "SUBSPICS0"), (10, 4, "FSPICS0"), (11, 2, "FSPIIO5"), (11, 3, "SUBSPID"),
    (11, 4, "FSPID"), (12, 2, "FSPIIO6"), (12, 3, "SUBSPICLK"), (12, 4, "FSPICLK"),
    (13, 2, "FSPIIO7"), (13, 3, "SUBSPIQ"), (13, 4, "FSPIQ"), (14, 2, "FSPIDQS"),
    (14, 3, "SUBSPIWP"), (14, 4, "FSPIWP"), (15, 2, "U0RTS"), (16, 2, "U0CTS"), (17, 2, "U1TXD"),
    (18, 2, "U1RXD"), (18, 3, "CLK_OUT3"), (19, 2, "U1RTS"), (19, 3, "CLK_OUT2"),
    (20, 2, "U1CTS"), (20, 3, "CLK_OUT1"), (33, 2, "FSPIHD"), (33, 3, "SUBSPIHD"),
    (33, 4, "SPIIO4"), (34, 2, "FSPICS0"), (34, 3, "SUBSPICS0"), (34, 4, "SPIIO5"),
    (35, 2, "FSPID"), (35, 3, "SUBSPID"), (35, 4, "SPIIO6"), (36, 2, "FSPICLK"),
    (36, 3, "SUBSPICLK"), (36, 4, "SPIIO7"), (37, 2, "FSPIQ"), (37, 3, "SUBSPIQ"),
    (37, 4, "SPIDQS"), (38, 2, "FSPIWP"), (38, 3, "SUBSPIWP"), (39, 2, "CLK_OUT3"),
    (39, 3, "SUBSPICS1"), (40, 2, "CLK_OUT2"), (41, 2, "CLK_OUT1"), (43, 0, "U0TXD"),
    (43, 2, "CLK_OUT1"), (44, 0, "U0RXD"), (44, 2, "CLK_OUT2"), (47, 2, "SUBSPICLK_P_DIFF"),
    (48, 2, "SUBSPICLK_N_DIFF"),
];

#[rustfmt::skip]
const S3_FIXED: &[(u8, &str)] = &[
    (19, "USB D-"), (20, "USB D+"), (26, "PSRAM CS"), (27, "Flash HD"), (28, "Flash WP"),
    (29, "Flash CS"), (30, "Flash CLK"), (31, "Flash Q"), (32, "Flash D"),
];

#[rustfmt::skip]
const S3_INPUTS: &[(u16, &str)] = &[
    (0, "SPIQ"), (1, "SPID"), (2, "SPIHD"), (3, "SPIWP"), (7, "SPID4"), (8, "SPID5"),
    (9, "SPID6"), (10, "SPID7"), (11, "SPIDQS"), (12, "U0RXD"), (13, "U0CTS"), (14, "U0DSR"),
    (15, "U1RXD"), (16, "U1CTS"), (17, "U1DSR"), (18, "U2RXD"), (19, "U2CTS"), (20, "U2DSR"),
    (21, "I2S1_MCLK"), (22, "I2S0O_BCK"), (23, "I2S0_MCLK"), (24, "I2S0O_WS"), (25, "I2S0I_SD"),
    (26, "I2S0I_BCK"), (27, "I2S0I_WS"), (28, "I2S1O_BCK"), (29, "I2S1O_WS"), (30, "I2S1I_SD"),
    (31, "I2S1I_BCK"), (32, "I2S1I_WS"), (33, "PCNT0_SIG_CH0"), (34, "PCNT0_SIG_CH1"),
    (35, "PCNT0_CTRL_CH0"), (36, "PCNT0_CTRL_CH1"), (37, "PCNT1_SIG_CH0"), (38, "PCNT1_SIG_CH1"),
    (39, "PCNT1_CTRL_CH0"), (40, "PCNT1_CTRL_CH1"), (41, "PCNT2_SIG_CH0"), (42, "PCNT2_SIG_CH1"),
    (43, "PCNT2_CTRL_CH0"), (44, "PCNT2_CTRL_CH1"), (45, "PCNT3_SIG_CH0"), (46, "PCNT3_SIG_CH1"),
    (47, "PCNT3_CTRL_CH0"), (48, "PCNT3_CTRL_CH1"), (51, "I2S0I_SD1"), (52, "I2S0I_SD2"),
    (53, "I2S0I_SD3"), (54, "CORE1_GPIO7"), (55, "USB_EXTPHY_VP"), (56, "USB_EXTPHY_VM"),
    (57, "USB_EXTPHY_RCV"), (58, "USB_OTG_IDDIG"), (59, "USB_OTG_AVALID"), (60, "USB_SRP_BVALID"),
    (61, "USB_OTG_VBUSVALID"), (62, "USB_SRP_SESSEND"), (66, "SPI3_CLK"), (67, "SPI3_Q"),
    (68, "SPI3_D"), (69, "SPI3_HD"), (70, "SPI3_WP"), (71, "SPI3_CS0"), (81, "RMT_SIG_0"),
    (82, "RMT_SIG_1"), (83, "RMT_SIG_2"), (84, "RMT_SIG_3"), (89, "I2CEXT0_SCL"),
    (90, "I2CEXT0_SDA"), (91, "I2CEXT1_SCL"), (92, "I2CEXT1_SDA"), (101, "FSPICLK"),
    (102, "FSPIQ"), (103, "FSPID"), (104, "FSPIHD"), (105, "FSPIWP"), (106, "FSPIIO4"),
    (107, "FSPIIO5"), (108, "FSPIIO6"), (109, "FSPIIO7"), (110, "FSPICS0"), (116, "TWAI_RX"),
    (120, "SUBSPIQ"), (121, "SUBSPID"), (122, "SUBSPIHD"), (123, "SUBSPIWP"),
    (129, "CORE1_GPIO0"), (130, "CORE1_GPIO1"), (131, "CORE1_GPIO2"), (133, "CAM_DATA_0"),
    (134, "CAM_DATA_1"), (135, "CAM_DATA_2"), (136, "CAM_DATA_3"), (137, "CAM_DATA_4"),
    (138, "CAM_DATA_5"), (139, "CAM_DATA_6"), (140, "CAM_DATA_7"), (141, "CAM_DATA_8"),
    (142, "CAM_DATA_9"), (143, "CAM_DATA_10"), (144, "CAM_DATA_11"), (145, "CAM_DATA_12"),
    (146, "CAM_DATA_13"), (147, "CAM_DATA_14"), (148, "CAM_DATA_15"), (149, "CAM_PCLK"),
    (150, "CAM_H_ENABLE"), (151, "CAM_H_SYNC"), (152, "CAM_V_SYNC"), (155, "SUBSPID4"),
    (156, "SUBSPID5"), (157, "SUBSPID6"), (158, "SUBSPID7"), (159, "SUBSPIDQS"),
    (160, "PWM0_SYNC0"), (161, "PWM0_SYNC1"), (162, "PWM0_SYNC2"), (163, "PWM0_F0"),
    (164, "PWM0_F1"), (165, "PWM0_F2"), (166, "PWM0_CAP0"), (167, "PWM0_CAP1"),
    (168, "PWM0_CAP2"), (169, "PWM1_SYNC0"), (170, "PWM1_SYNC1"), (171, "PWM1_SYNC2"),
    (172, "PWM1_F0"), (173, "PWM1_F1"), (174, "PWM1_F2"), (175, "PWM1_CAP0"), (176, "PWM1_CAP1"),
    (177, "PWM1_CAP2"), (178, "SDHOST_CCMD_IN_1"), (179, "SDHOST_CCMD_IN_2"),
    (180, "SDHOST_CDATA_IN_10"), (181, "SDHOST_CDATA_IN_11"), (182, "SDHOST_CDATA_IN_12"),
    (183, "SDHOST_CDATA_IN_13"), (184, "SDHOST_CDATA_IN_14"), (185, "SDHOST_CDATA_IN_15"),
    (186, "SDHOST_CDATA_IN_16"), (187, "SDHOST_CDATA_IN_17"), (192, "SDHOST_DATA_STROBE_1"),
    (193, "SDHOST_DATA_STROBE_2"), (194, "SDHOST_CARD_DETECT_N_1"),
    (195, "SDHOST_CARD_DETECT_N_2"), (196, "SDHOST_CARD_WRITE_PRT_1"),
    (197, "SDHOST_CARD_WRITE_PRT_2"), (198, "SDHOST_CARD_INT_N_1"), (199, "SDHOST_CARD_INT_N_2"),
    (213, "SDHOST_CDATA_IN_20"), (214, "SDHOST_CDATA_IN_21"), (215, "SDHOST_CDATA_IN_22"),
    (216, "SDHOST_CDATA_IN_23"), (217, "SDHOST_CDATA_IN_24"), (218, "SDHOST_CDATA_IN_25"),
    (219, "SDHOST_CDATA_IN_26"), (220, "SDHOST_CDATA_IN_27"), (221, "PRO_ALONEGPIO0"),
    (222, "PRO_ALONEGPIO1"), (223, "PRO_ALONEGPIO2"), (224, "PRO_ALONEGPIO3"),
    (225, "PRO_ALONEGPIO4"), (226, "PRO_ALONEGPIO5"), (227, "PRO_ALONEGPIO6"),
    (228, "PRO_ALONEGPIO7"), (251, "USB_JTAG_TDO_BRIDGE"), (252, "CORE1_GPIO3"),
    (253, "CORE1_GPIO4"), (254, "CORE1_GPIO5"), (255, "CORE1_GPIO6"),
];

#[rustfmt::skip]
const S3_OUTPUTS: &[(u16, &str)] = &[
    (0, "SPIQ"), (1, "SPID"), (2, "SPIHD"), (3, "SPIWP"), (4, "SPICLK"), (5, "SPICS0"),
    (6, "SPICS1"), (7, "SPID4"), (8, "SPID5"), (9, "SPID6"), (10, "SPID7"), (11, "SPIDQS"),
    (12, "U0TXD"), (13, "U0RTS"), (14, "U0DTR"), (15, "U1TXD"), (16, "U1RTS"), (17, "U1DTR"),
    (18, "U2TXD"), (19, "U2RTS"), (20, "U2DTR"), (21, "I2S1_MCLK"), (22, "I2S0O_BCK"),
    (23, "I2S0_MCLK"), (24, "I2S0O_WS"), (25, "I2S0O_SD"), (26, "I2S0I_BCK"), (27, "I2S0I_WS"),
    (28, "I2S1O_BCK"), (29, "I2S1O_WS"), (30, "I2S1O_SD"), (31, "I2S1I_BCK"), (32, "I2S1I_WS"),
    (54, "CORE1_GPIO7"), (55, "USB_EXTPHY_OEN"), (57, "USB_EXTPHY_VPO"), (58, "USB_EXTPHY_VMO"),
    (66, "SPI3_CLK"), (67, "SPI3_Q"), (68, "SPI3_D"), (69, "SPI3_HD"), (70, "SPI3_WP"),
    (71, "SPI3_CS0"), (72, "SPI3_CS1"), (73, "LEDC_LS_SIG0"), (74, "LEDC_LS_SIG1"),
    (75, "LEDC_LS_SIG2"), (76, "LEDC_LS_SIG3"), (77, "LEDC_LS_SIG4"), (78, "LEDC_LS_SIG5"),
    (79, "LEDC_LS_SIG6"), (80, "LEDC_LS_SIG7"), (81, "RMT_SIG_0"), (82, "RMT_SIG_1"),
    (83, "RMT_SIG_2"), (84, "RMT_SIG_3"), (89, "I2CEXT0_SCL"), (90, "I2CEXT0_SDA"),
    (91, "I2CEXT1_SCL"), (92, "I2CEXT1_SDA"), (93, "GPIO_SD0"), (94, "GPIO_SD1"),
    (95, "GPIO_SD2"), (96, "GPIO_SD3"), (97, "GPIO_SD4"), (98, "GPIO_SD5"), (99, "GPIO_SD6"),
    (100, "GPIO_SD7"), (101, "FSPICLK"), (102, "FSPIQ"), (103, "FSPID"), (104, "FSPIHD"),
    (105, "FSPIWP"), (106, "FSPIIO4"), (107, "FSPIIO5"), (108, "FSPIIO6"), (109, "FSPIIO7"),
    (110, "FSPICS0"), (111, "FSPICS1"), (112, "FSPICS2"), (113, "FSPICS3"), (114, "FSPICS4"),
    (115, "FSPICS5"), (116, "TWAI_TX"), (119, "SUBSPICLK"), (120, "SUBSPIQ"), (121, "SUBSPID"),
    (122, "SUBSPIHD"), (123, "SUBSPIWP"), (124, "SUBSPICS0"), (125, "SUBSPICS1"),
    (126, "FSPIDQS"), (127, "SPI3_CS2"), (128, "I2S0O_SD1"), (129, "CORE1_GPIO0"),
    (130, "CORE1_GPIO1"), (131, "CORE1_GPIO2"), (132, "LCD_CS"), (133, "LCD_DATA_0"),
    (134, "LCD_DATA_1"), (135, "LCD_DATA_2"), (136, "LCD_DATA_3"), (137, "LCD_DATA_4"),
    (138, "LCD_DATA_5"), (139, "LCD_DATA_6"), (140, "LCD_DATA_7"), (141, "LCD_DATA_8"),
    (142, "LCD_DATA_9"), (143, "LCD_DATA_10"), (144, "LCD_DATA_11"), (145, "LCD_DATA_12"),
    (146, "LCD_DATA_13"), (147, "LCD_DATA_14"), (148, "LCD_DATA_15"), (149, "CAM_CLK"),
    (150, "LCD_H_ENABLE"), (151, "LCD_H_SYNC"), (152, "LCD_V_SYNC"), (153, "LCD_DC"),
    (154, "LCD_PCLK"), (155, "SUBSPID4"), (156, "SUBSPID5"), (157, "SUBSPID6"), (158, "SUBSPID7"),
    (159, "SUBSPIDQS"), (160, "PWM0_0A"), (161, "PWM0_0B"), (162, "PWM0_1A"), (163, "PWM0_1B"),
    (164, "PWM0_2A"), (165, "PWM0_2B"), (166, "PWM1_0A"), (167, "PWM1_0B"), (168, "PWM1_1A"),
    (169, "PWM1_1B"), (170, "PWM1_2A"), (171, "PWM1_2B"), (172, "SDHOST_CCLK_OUT_1"),
    (173, "SDHOST_CCLK_OUT_2"), (174, "SDHOST_RST_N_1"), (175, "SDHOST_RST_N_2"),
    (176, "SDHOST_CCMD_OD_PULLUP_EN_N"), (177, "SDIO_TOHOST_INT"), (178, "SDHOST_CCMD_OUT_1"),
    (179, "SDHOST_CCMD_OUT_2"), (180, "SDHOST_CDATA_OUT_10"), (181, "SDHOST_CDATA_OUT_11"),
    (182, "SDHOST_CDATA_OUT_12"), (183, "SDHOST_CDATA_OUT_13"), (184, "SDHOST_CDATA_OUT_14"),
    (185, "SDHOST_CDATA_OUT_15"), (186, "SDHOST_CDATA_OUT_16"), (187, "SDHOST_CDATA_OUT_17"),
    (213, "SDHOST_CDATA_OUT_20"), (214, "SDHOST_CDATA_OUT_21"), (215, "SDHOST_CDATA_OUT_22"),
    (216, "SDHOST_CDATA_OUT_23"), (217, "SDHOST_CDATA_OUT_24"), (218, "SDHOST_CDATA_OUT_25"),
    (219, "SDHOST_CDATA_OUT_26"), (220, "SDHOST_CDATA_OUT_27"), (221, "PRO_ALONEGPIO0"),
    (222, "PRO_ALONEGPIO1"), (223, "PRO_ALONEGPIO2"), (224, "PRO_ALONEGPIO3"),
    (225, "PRO_ALONEGPIO4"), (226, "PRO_ALONEGPIO5"), (227, "PRO_ALONEGPIO6"),
    (228, "PRO_ALONEGPIO7"), (251, "USB_JTAG_TRST"), (252, "CORE1_GPIO3"), (253, "CORE1_GPIO4"),
    (254, "CORE1_GPIO5"), (255, "CORE1_GPIO6"), (256, "GPIO"),
];

#[rustfmt::skip]
const C6_FUNCTIONS: &[(u8, u32, &str)] = &[
    (2, 2, "FSPIQ"), (4, 2, "FSPIHD"), (5, 2, "FSPIWP"), (6, 2, "FSPICLK"), (7, 2, "FSPID"),
    (16, 0, "U0TXD"), (16, 2, "FSPICS0"), (17, 0, "U0RXD"), (17, 2, "FSPICS1"),
    (18, 2, "FSPICS2"), (19, 2, "FSPICS3"), (20, 2, "FSPICS4"), (21, 2, "FSPICS5"),
];

#[rustfmt::skip]
const C6_FIXED: &[(u8, &str)] = &[
    (12, "USB D-"), (13, "USB D+"), (24, "Flash CS"), (25, "Flash Q"), (26, "Flash WP"),
    (27, "Flash VDD"), (28, "Flash HD"), (29, "Flash CLK"), (30, "Flash D"),
];

#[rustfmt::skip]
const C6_INPUTS: &[(u16, &str)] = &[
    (0, "EXT_ADC_START"), (6, "U0RXD"), (7, "U0CTS"), (8, "U0DSR"), (9, "U1RXD"), (10, "U1CTS"),
    (11, "U1DSR"), (12, "I2S_MCLK"), (13, "I2SO_BCK"), (14, "I2SO_WS"), (15, "I2SI_SD"),
    (16, "I2SI_BCK"), (17, "I2SI_WS"), (19, "USB_JTAG_TDO_BRIDGE"), (20, "CPU_TESTBUS0"),
    (21, "CPU_TESTBUS1"), (22, "CPU_TESTBUS2"), (23, "CPU_TESTBUS3"), (24, "CPU_TESTBUS4"),
    (25, "CPU_TESTBUS5"), (26, "CPU_TESTBUS6"), (27, "CPU_TESTBUS7"), (28, "CPU_GPIO_0"),
    (29, "CPU_GPIO_1"), (30, "CPU_GPIO_2"), (31, "CPU_GPIO_3"), (32, "CPU_GPIO_4"),
    (33, "CPU_GPIO_5"), (34, "CPU_GPIO_6"), (35, "CPU_GPIO_7"), (37, "USB_JTAG_TMS"),
    (40, "USB_EXTPHY_OEN"), (41, "USB_EXTPHY_VM"), (42, "USB_EXTPHY_VPO"), (45, "I2CEXT0_SCL"),
    (46, "I2CEXT0_SDA"), (47, "PARL_RX_DATA0"), (48, "PARL_RX_DATA1"), (49, "PARL_RX_DATA2"),
    (50, "PARL_RX_DATA3"), (51, "PARL_RX_DATA4"), (52, "PARL_RX_DATA5"), (53, "PARL_RX_DATA6"),
    (54, "PARL_RX_DATA7"), (55, "PARL_RX_DATA8"), (56, "PARL_RX_DATA9"), (57, "PARL_RX_DATA10"),
    (58, "PARL_RX_DATA11"), (59, "PARL_RX_DATA12"), (60, "PARL_RX_DATA13"), (61, "PARL_RX_DATA14"),
    (62, "PARL_RX_DATA15"), (63, "FSPICLK"), (64, "FSPIQ"), (65, "FSPID"), (66, "FSPIHD"),
    (67, "FSPIWP"), (68, "FSPICS0"), (69, "PARL_RX_CLK"), (70, "PARL_TX_CLK"), (71, "RMT_SIG_0"),
    (72, "RMT_SIG_1"), (73, "TWAI0_RX"), (77, "TWAI1_RX"), (87, "PWM0_SYNC0"), (88, "PWM0_SYNC1"),
    (89, "PWM0_SYNC2"), (90, "PWM0_F0"), (91, "PWM0_F1"), (92, "PWM0_F2"), (93, "PWM0_CAP0"),
    (94, "PWM0_CAP1"), (95, "PWM0_CAP2"), (97, "SIG_IN_FUNC97"), (98, "SIG_IN_FUNC98"),
    (99, "SIG_IN_FUNC99"), (100, "SIG_IN_FUNC100"), (101, "PCNT0_SIG_CH0"), (102, "PCNT0_SIG_CH1"),
    (103, "PCNT0_CTRL_CH0"), (104, "PCNT0_CTRL_CH1"), (105, "PCNT1_SIG_CH0"),
    (106, "PCNT1_SIG_CH1"), (107, "PCNT1_CTRL_CH0"), (108, "PCNT1_CTRL_CH1"),
    (109, "PCNT2_SIG_CH0"), (110, "PCNT2_SIG_CH1"), (111, "PCNT2_CTRL_CH0"),
    (112, "PCNT2_CTRL_CH1"), (113, "PCNT3_SIG_CH0"), (114, "PCNT3_SIG_CH1"),
    (115, "PCNT3_CTRL_CH0"), (116, "PCNT3_CTRL_CH1"), (121, "SPIQ"), (122, "SPID"), (123, "SPIHD"),
    (124, "SPIWP"),
];

#[rustfmt::skip]
const C6_OUTPUTS: &[(u16, &str)] = &[
    (0, "LEDC_LS_SIG0"), (1, "LEDC_LS_SIG1"), (2, "LEDC_LS_SIG2"), (3, "LEDC_LS_SIG3"),
    (4, "LEDC_LS_SIG4"), (5, "LEDC_LS_SIG5"), (6, "U0TXD"), (7, "U0RTS"), (8, "U0DTR"),
    (9, "U1TXD"), (10, "U1RTS"), (11, "U1DTR"), (12, "I2S_MCLK"), (13, "I2SO_BCK"),
    (14, "I2SO_WS"), (15, "I2SO_SD"), (16, "I2SI_BCK"), (17, "I2SI_WS"), (18, "I2SO_SD1"),
    (19, "USB_JTAG_TDO_BRIDGE"), (20, "CPU_TESTBUS0"), (21, "CPU_TESTBUS1"), (22, "CPU_TESTBUS2"),
    (23, "CPU_TESTBUS3"), (24, "CPU_TESTBUS4"), (25, "CPU_TESTBUS5"), (26, "CPU_TESTBUS6"),
    (27, "CPU_TESTBUS7"), (28, "CPU_GPIO_0"), (29, "CPU_GPIO_1"), (30, "CPU_GPIO_2"),
    (31, "CPU_GPIO_3"), (32, "CPU_GPIO_4"), (33, "CPU_GPIO_5"), (34, "CPU_GPIO_6"),
    (35, "CPU_GPIO_7"), (36, "USB_JTAG_TCK"), (37, "USB_JTAG_TMS"), (38, "USB_JTAG_TDI"),
    (39, "USB_JTAG_TDO"), (45, "I2CEXT0_SCL"), (46, "I2CEXT0_SDA"), (47, "PARL_TX_DATA0"),
    (48, "PARL_TX_DATA1"), (49, "PARL_TX_DATA2"), (50, "PARL_TX_DATA3"), (51, "PARL_TX_DATA4"),
    (52, "PARL_TX_DATA5"), (53, "PARL_TX_DATA6"), (54, "PARL_TX_DATA7"), (55, "PARL_TX_DATA8"),
    (56, "PARL_TX_DATA9"), (57, "PARL_TX_DATA10"), (58, "PARL_TX_DATA11"), (59, "PARL_TX_DATA12"),
    (60, "PARL_TX_DATA13"), (61, "PARL_TX_DATA14"), (62, "PARL_TX_DATA15"), (63, "FSPICLK"),
    (64, "FSPIQ"), (65, "FSPID"), (66, "FSPIHD"), (67, "FSPIWP"), (68, "FSPICS0"),
    (69, "SDIO_TOHOST_INT"), (70, "PARL_TX_CLK"), (71, "RMT_SIG_0"), (72, "RMT_SIG_1"),
    (73, "TWAI0_TX"), (74, "TWAI0_BUS_OFF_ON"), (75, "TWAI0_CLKOUT"), (76, "TWAI0_STANDBY"),
    (77, "TWAI1_TX"), (78, "TWAI1_BUS_OFF_ON"), (79, "TWAI1_CLKOUT"), (80, "TWAI1_STANDBY"),
    (83, "GPIO_SD0"), (84, "GPIO_SD1"), (85, "GPIO_SD2"), (86, "GPIO_SD3"), (87, "PWM0_0A"),
    (88, "PWM0_0B"), (89, "PWM0_1A"), (90, "PWM0_1B"), (91, "PWM0_2A"), (92, "PWM0_2B"),
    (97, "SIG_IN_FUNC97"), (98, "SIG_IN_FUNC98"), (99, "SIG_IN_FUNC99"), (100, "SIG_IN_FUNC100"),
    (101, "FSPICS1"), (102, "FSPICS2"), (103, "FSPICS3"), (104, "FSPICS4"), (105, "FSPICS5"),
    (114, "SPICLK"), (115, "SPICS0"), (116, "SPICS1"), (117, "GPIO_TASK_MATRIX_OUT0"),
    (118, "GPIO_TASK_MATRIX_OUT1"), (119, "GPIO_TASK_MATRIX_OUT2"), (120, "GPIO_TASK_MATRIX_OUT3"),
    (121, "SPIQ"), (122, "SPID"), (123, "SPIHD"), (124, "SPIWP"), (125, "CLK_OUT_OUT1"),
    (126, "CLK_OUT_OUT2"), (127, "CLK_OUT_OUT3"), (128, "GPIO"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::parse_words;

    fn words() -> BTreeMap<u64, u32> {
        let mut words = parse_words(include_str!("../../../tests/fixtures/probe-iomux-c6.txt"));
        words.extend(parse_words(include_str!(
            "../../../tests/fixtures/probe-gpio-c6.txt"
        )));
        words
    }

    #[test]
    fn the_c6_pins_decode_from_its_registers() {
        let map = map("esp32c6").unwrap();
        assert_eq!(map.spans(), [(0x6009_0000, 1396)]);
        let pins = map.pins(&words());
        assert_eq!(pins.len(), 31);
        let led = &pins[15];
        assert!(led.is_output() && !led.driven && !led.level);
        assert!(!led.pad.input_enabled && !led.shown_level());
        assert_eq!((led.function, led.label.as_deref()), (1, None));
        let boot = &pins[9];
        assert!(boot.level && !boot.is_output());
        assert_eq!(boot.pad.pull, Pull::Up);
        assert!(boot.pad.input_enabled);
        assert_eq!(pins[16].label.as_deref(), Some("UART0 TX"));
        assert_eq!(pins[17].label.as_deref(), Some("UART0 RX"));
        assert_eq!(pins[13].label.as_deref(), Some("USB D+"));
        assert_eq!(pins[4].label, None);
        assert_eq!(pins[20].label, None);
        assert!(map.pins(&BTreeMap::new()).iter().all(|pin| !pin.level));
    }

    #[test]
    fn a_matrix_input_is_read_from_its_routed_bit() {
        let map = map("esp32c6").unwrap();
        let mut words = words();
        let in_sel = |signal: u64| map.gpio + map.in_sel + 4 * signal;
        words.insert(in_sel(9), 0x85);
        words.insert(in_sel(10), 0x44);
        let pins = map.pins(&words);
        assert_eq!(pins[5].inputs, vec!["U1RXD".to_string()]);
        assert_eq!(pins[5].label.as_deref(), Some("UART1 RX"));
        assert!(pins[4].inputs.is_empty());
        assert!(map
            .pins(&self::words())
            .iter()
            .all(|pin| pin.gpio == 17 || pin.inputs.is_empty()));
    }

    #[test]
    fn signal_names_read_like_the_peripheral() {
        assert_eq!(friendly("U0TXD"), "UART0 TX");
        assert_eq!(friendly("U1RTS"), "UART1 RTS");
        assert_eq!(friendly("LEDC_LS_SIG3"), "LEDC 3");
        assert_eq!(friendly("I2CEXT0_SDA"), "I2C0 SDA");
        assert_eq!(friendly("FSPICLK"), "SPI2 CLK");
        assert_eq!(friendly("PCNT0_SIG_CH0"), "PCNT0 SIG CH0");
        assert!(map("esp32").is_none());
    }

    #[test]
    fn the_s3_reads_its_two_blocks_apart() {
        let map = map("esp32s3").unwrap();
        assert_eq!(map.spans(), [(0x6000_9000, 50), (0x6000_4000, 390)]);
        assert_eq!(map.spans()[1].0 + 4 * map.spans()[1].1, 0x6000_4618);
        let mut words = BTreeMap::new();
        let io_mux = |gpio: u64| map.io_mux + 4 + 4 * gpio;
        let out_sel = |gpio: u64| map.gpio + map.out_sel + 4 * gpio;
        for gpio in 0..49 {
            words.insert(io_mux(gpio), 0x1a00);
            words.insert(out_sel(gpio), 0x100);
        }
        words.insert(io_mux(43), 0x0800);
        words.insert(out_sel(43), 12);
        words.insert(io_mux(44), 0x0a00);
        words.insert(map.gpio + map.in_sel + 4 * 12, 0x80 | 0x2c);
        words.insert(map.gpio + 0x2c, 1 << (48 - 32));
        words.insert(map.gpio + 0x10, 1 << (48 - 32));
        words.insert(map.gpio + 0x3c, 1 << 0);
        words.insert(io_mux(48), 0x1000);
        words.insert(out_sel(48), 0x100);
        let pins = map.pins(&words);
        assert_eq!(pins.len(), 45);
        assert!(pins.iter().all(|pin| !(22..=25).contains(&pin.gpio)));
        let pin = |gpio: u8| pins.iter().find(|pin| pin.gpio == gpio).unwrap();
        assert_eq!(pin(43).label.as_deref(), Some("UART0 TX"));
        assert_eq!(pin(44).label.as_deref(), Some("UART0 RX"));
        assert_eq!(pin(44).inputs, ["U0RXD"]);
        assert_eq!(pin(19).label.as_deref(), Some("USB D-"));
        assert!(pin(0).level && !pin(0).is_output());
        let led = pin(48);
        assert!(led.is_output() && led.driven && led.label.is_none());
        assert_eq!(pin(39).label, None);
    }
}
