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

const MCU_SEL_SHIFT: u32 = 12;
const MCU_SEL_MASK: u32 = 0x7;
const FUN_WPD: u32 = 1 << 7;
const FUN_WPU: u32 = 1 << 8;
const FUN_IE: u32 = 1 << 9;
const FUN_DRV_SHIFT: u32 = 10;

impl GpioMap {
    pub fn span(&self) -> (u64, u64) {
        let end = self.gpio + self.out_sel + 4 * u64::from(self.pins);
        (self.io_mux, (end - self.io_mux) / 4)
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

    pub fn pin(&self, words: &BTreeMap<u64, u32>, gpio: u8) -> PinState {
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
        let inputs: Vec<String> = (0..self.in_signals)
            .filter(|signal| {
                let config = word(words, self.gpio + self.in_sel + 4 * u64::from(*signal));
                config & self.in_bits.routed != 0
                    && config & self.in_bits.pin_bits == u32::from(gpio)
            })
            .filter_map(|signal| {
                self.inputs
                    .iter()
                    .find(|(index, _)| *index == signal)
                    .map(|(_, name)| (*name).to_string())
            })
            .collect();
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
        (0..self.pins).map(|gpio| self.pin(words, gpio)).collect()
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
        _ => None,
    }
}

static ESP32C6: GpioMap = GpioMap {
    chip: "esp32c6",
    pins: 31,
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
        assert_eq!(map.span(), (0x6009_0000, 1396));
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
}
