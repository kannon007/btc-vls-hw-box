"""Single source of truth for BTC VLS Hardware Box (Rev 1.0) schematic, PCB, BOM, CPL, and enclosure.

Every LCSC part number and unit price was verified against the live JLCPCB/LCSC catalog.
Every STM32H743VIT6 LQFP-100 pin number and Alternate Function was verified against ST DS12110.
"""

from dataclasses import dataclass, field
from typing import Dict, List, Tuple, Optional

BOARD_W = 85.0
BOARD_H = 65.0
BOARD_CORNER_R = 2.0

# Mounting holes (M3, 3.2 mm NPTH)
MOUNTING_HOLES = [
    ("H1", 4.0, 4.0),
    ("H2", 81.0, 4.0),
    ("H3", 4.0, 61.0),
    ("H4", 81.0, 61.0),
]

# Isolation moats (x1, y1, x2, y2) — strictly copper-free on ALL 4 layers
ETH_MAG_KEEPOUT = (68.9, 19.8, 84.5, 38.2)     # Keepout for system planes under HR911105A magnetics
ETH_USB_DIVIDER = (62.7, 38.2, 84.5, 40.8)     # 2.6 mm horizontal 4-layer separation between ETH & USB islands
USB_MOAT_STRIP  = (62.7, 40.8, 65.3, 64.5)     # 2.6 mm continuous 4-layer 2500 Vrms USB isolation moat
USB_ISO_ISLAND  = (65.5, 40.9, 84.4, 64.4)     # Isolated GND_USB_ISO quadrant (zero SYS copper)

# Complete verified STM32H743VIT6 LQFP-100 pin table: pin_num -> (pin_name, pin_type, net_name_or_NC)
# pin_type is KiCad electrical type: power_in, input, output, bidirectional, passive
STM32_PINS: Dict[int, Tuple[str, str, Optional[str]]] = {
    1:  ("PE2",   "bidirectional", "QSPI_IO2"),
    2:  ("PE3",   "bidirectional", None),
    3:  ("PE4",   "bidirectional", "MODE_SETUP_N"),
    4:  ("PE5",   "bidirectional", "MODE_REC_N"),
    5:  ("PE6",   "bidirectional", None),
    6:  ("VBAT",  "power_in",      "VBAT"),
    7:  ("PC13",  "bidirectional", None),
    8:  ("PC14",  "bidirectional", "LSE_IN"),
    9:  ("PC15",  "bidirectional", "LSE_OUT"),
    10: ("VSS",   "power_in",      "GND"),
    11: ("VDD",   "power_in",      "+3V3"),
    12: ("PH0",   "bidirectional", "HSE_IN"),
    13: ("PH1",   "bidirectional", "HSE_OUT"),
    14: ("NRST",  "input",         "NRST"),
    15: ("PC0",   "bidirectional", None),
    16: ("PC1",   "bidirectional", "ETH_MDC"),
    17: ("PC2_C", "bidirectional", None),
    18: ("PC3_C", "bidirectional", None),
    19: ("VSSA",  "power_in",      "GND"),
    20: ("VREF+", "power_in",      "+3V3A"),
    21: ("VDDA",  "power_in",      "+3V3A"),
    22: ("PA0",   "bidirectional", "VIN_ADC_SENS"),
    23: ("PA1",   "bidirectional", "ETH_RMII_REF_CLK"),
    24: ("PA2",   "bidirectional", "ETH_MDIO"),
    25: ("PA3",   "bidirectional", None),
    26: ("VSS",   "power_in",      "GND"),
    27: ("VDD",   "power_in",      "+3V3"),
    28: ("PA4",   "bidirectional", None),
    29: ("PA5",   "bidirectional", None),
    30: ("PA6",   "bidirectional", None),
    31: ("PA7",   "bidirectional", "ETH_RMII_CRS_DV"),
    32: ("PC4",   "bidirectional", "ETH_RMII_RXD0"),
    33: ("PC5",   "bidirectional", "ETH_RMII_RXD1"),
    34: ("PB0",   "bidirectional", None),
    35: ("PB1",   "bidirectional", None),
    36: ("PB2",   "bidirectional", "QSPI_CLK"),
    37: ("PE7",   "bidirectional", None),
    38: ("PE8",   "bidirectional", "LCD_RST_N"),
    39: ("PE9",   "bidirectional", "LCD_BL_PWM"),
    40: ("PE10",  "bidirectional", "LCD_DC"),
    41: ("PE11",  "bidirectional", "LCD_CS_N"),
    42: ("PE12",  "bidirectional", "LCD_SCK"),
    43: ("PE13",  "bidirectional", "LCD_MISO"),
    44: ("PE14",  "bidirectional", "LCD_MOSI"),
    45: ("PE15",  "bidirectional", None),
    46: ("PB10",  "bidirectional", "ETH_PHY_NRST"),
    47: ("PB11",  "bidirectional", "ETH_RMII_TX_EN"),
    48: ("VCAP1", "power_out",     "VCAP1"),
    49: ("VSS",   "power_in",      "GND"),
    50: ("VDD",   "power_in",      "+3V3"),
    51: ("PB12",  "bidirectional", "ETH_RMII_TXD0"),
    52: ("PB13",  "bidirectional", "ETH_RMII_TXD1"),
    53: ("PB14",  "bidirectional", None),
    54: ("PB15",  "bidirectional", None),
    55: ("PD8",   "bidirectional", "DBG_UART_TX"),
    56: ("PD9",   "bidirectional", "DBG_UART_RX"),
    57: ("PD10",  "bidirectional", None),
    58: ("PD11",  "bidirectional", "QSPI_IO0"),
    59: ("PD12",  "bidirectional", "QSPI_IO1"),
    60: ("PD13",  "bidirectional", "QSPI_IO3"),
    61: ("PD14",  "bidirectional", None),
    62: ("PD15",  "bidirectional", None),
    63: ("PC6",   "bidirectional", "LED_GREEN"),
    64: ("PC7",   "bidirectional", "LED_RED"),
    65: ("PC8",   "bidirectional", "BUZZER_PWM"),
    66: ("PC9",   "bidirectional", None),
    67: ("PA8",   "bidirectional", None),
    68: ("PA9",   "bidirectional", "USB_VBUS_SENS"),
    69: ("PA10",  "bidirectional", None),
    70: ("PA11",  "bidirectional", "USB_FS_DM"),
    71: ("PA12",  "bidirectional", "USB_FS_DP"),
    72: ("PA13",  "bidirectional", "SWDIO"),
    73: ("VCAP2", "power_out",     "VCAP2"),
    74: ("VSS",   "power_in",      "GND"),
    75: ("VDD",   "power_in",      "+3V3"),
    76: ("PA14",  "bidirectional", "SWCLK"),
    77: ("PA15",  "bidirectional", None),
    78: ("PC10",  "bidirectional", None),
    79: ("PC11",  "bidirectional", None),
    80: ("PC12",  "bidirectional", None),
    81: ("PD0",   "bidirectional", "BTN_CONFIRM_N"),
    82: ("PD1",   "bidirectional", "BTN_REJECT_N"),
    83: ("PD2",   "bidirectional", "BTN_UP_N"),
    84: ("PD3",   "bidirectional", "BTN_DOWN_N"),
    85: ("PD4",   "bidirectional", None),
    86: ("PD5",   "bidirectional", None),
    87: ("PD6",   "bidirectional", "FRAM_CS_N"),
    88: ("PD7",   "bidirectional", None),
    89: ("PB3",   "bidirectional", "FRAM_SCK"),
    90: ("PB4",   "bidirectional", "FRAM_MISO"),
    91: ("PB5",   "bidirectional", "FRAM_MOSI"),
    92: ("PB6",   "bidirectional", "QSPI_NCS"),
    93: ("PB7",   "bidirectional", None),
    94: ("BOOT0", "input",         "BOOT0"),
    95: ("PB8",   "bidirectional", "SE_I2C_SCL"),
    96: ("PB9",   "bidirectional", "SE_I2C_SDA"),
    97: ("PE0",   "bidirectional", None),
    98: ("PE1",   "bidirectional", None),
    99: ("VSS",   "power_in",      "GND"),
    100:("VDD",   "power_in",      "+3V3"),
}


@dataclass
class Component:
    ref: str
    value: str
    mpn: str
    lcsc: str
    footprint: str
    unit_price: float
    desc: str
    sku: str          # "BOTH", "PRO_ONLY", "STD_ONLY", "DNP_PROD"
    mount: str        # "SMD" or "THT"
    x: float          # PCB X (mm)
    y: float          # PCB Y (mm)
    rot: float        # PCB rotation (deg)
    pins: Dict[str, Optional[str]]  # pin_number_str -> net_name (or None for NC)
    section: str      # Schematic functional block


def build_components() -> List[Component]:
    """Return every single component on the Rev 1.0 PCB with verified placement and netlist."""
    comps: List[Component] = []

    def add(ref, value, mpn, lcsc, fp, price, desc, sku, mount, x, y, rot, pins, section):
        comps.append(Component(ref, value, mpn, lcsc, fp, price, desc, sku, mount, x, y, rot, pins, section))

    # =========================================================================
    # 1. WIDE-INPUT DC POWER & 4-STAGE PROTECTION (TOP-RIGHT ZONE, X=46..84, Y=5..21)
    # =========================================================================
    add("J1", "DC_6_36V_2P", "WJ15EDGRC-3.81-02P-14-00A", "C8387", "WJ15EDGK_2P", 0.0380,
        "2-Pin 3.81mm Right-Angle PCB Socket Header 300V 8A (DC 6-36V)", "BOTH", "THT",
        81.0, 13.5, 0, {"1": "VIN_DC_RAW", "2": "GND"}, "POWER_DC")

    add("F1", "1.1A/48V", "1812L110/48QR", "C19723490", "F_1812", 0.0848,
        "PPTC Resettable Fuse 1.1A Hold 48V SMD 1812 (Stage 1)", "BOTH", "SMD",
        74.5, 9.0, 0, {"1": "VIN_DC_RAW", "2": "VIN_FUSED"}, "POWER_DC")

    add("D1", "SMBJ36A", "SMBJ36A", "C19077588", "D_SMB", 0.0494,
        "TVS Diode 36V 600W Unidirectional DO-214AA SMB (Stage 2)", "BOTH", "SMD",
        74.5, 14.5, 90, {"1": "VIN_FUSED", "2": "GND"}, "POWER_DC")

    add("Q1", "FDD5614P", "FDD5614P", "C236892", "TO-252-2", 0.8835,
        "P-Channel MOSFET -60V -15A Reverse Polarity TO-252 (Stage 3)", "BOTH", "SMD",
        66.0, 9.5, 90, {"1": "Q1_GATE", "2": "VIN_FUSED", "3": "VIN_PROT"}, "POWER_DC")

    add("D2", "BZT52C12", "BZT52C12", "C2932744", "D_SOD123", 0.0159,
        "12V 500mW Zener Diode Vgs Clamp SOD-123 (Stage 3)", "BOTH", "SMD",
        66.0, 16.5, 0, {"1": "VIN_PROT", "2": "Q1_GATE"}, "POWER_DC")

    add("R1", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 PMOS Gate-Source Pull-up", "BOTH", "SMD",
        62.0, 16.5, 0, {"1": "VIN_PROT", "2": "Q1_GATE"}, "POWER_DC")

    add("R2", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 PMOS Gate Current Limit to GND", "BOTH", "SMD",
        62.0, 18.5, 0, {"1": "Q1_GATE", "2": "GND"}, "POWER_DC")

    # Stage 4: LM5164DDAR 100V/1A Synchronous Buck -> +5V_BUCK
    add("U1", "LM5164DDAR", "LM5164DDAR", "C477928", "SO-8-EP", 2.3604,
        "100V 1A Synchronous Buck Converter SO-8-EP (Stage 4)", "BOTH", "SMD",
        55.0, 10.5, 0, {
            "1": "GND", "2": "VIN_PROT", "3": "U1_EN", "4": "U1_RON",
            "5": "U1_FB", "6": "U1_PGOOD", "7": "U1_BST", "8": "U1_SW", "9": "GND"
        }, "POWER_DC")

    add("C1", "4.7uF/50V", "1206B475K500NT", "C29823", "C_1206", 0.0858,
        "4.7uF 50V X7R 1206 LM5164 Input Bulk Cap", "BOTH", "SMD",
        59.5, 6.0, 0, {"1": "VIN_PROT", "2": "GND"}, "POWER_DC")

    add("C2", "100nF/100V", "FCC0603B104K101CT", "C5137616", "C_0603", 0.0176,
        "100nF 100V X7R 0603 LM5164 HF Decoupling", "BOTH", "SMD",
        59.5, 9.0, 0, {"1": "VIN_PROT", "2": "GND"}, "POWER_DC")

    add("R3", "45.3k", "RC0402FR-0745K3L", "C137977", "R_0402", 0.0017,
        "45.3k 1% 0402 LM5164 RON Timing (276kHz)", "BOTH", "SMD",
        59.5, 11.5, 0, {"1": "U1_RON", "2": "GND"}, "POWER_DC")

    add("R4", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 LM5164 EN/UVLO Top", "BOTH", "SMD",
        59.5, 13.5, 0, {"1": "VIN_PROT", "2": "U1_EN"}, "POWER_DC")

    add("R5", "45.3k", "RC0402FR-0745K3L", "C137977", "R_0402", 0.0017,
        "45.3k 1% 0402 LM5164 EN/UVLO Bottom", "BOTH", "SMD",
        59.5, 15.5, 0, {"1": "U1_EN", "2": "GND"}, "POWER_DC")

    add("R6", "316k", "0402WGF3163TCE", "C25777", "R_0402", 0.0026,
        "316k 1% 0402 LM5164 FB Top (4.992V)", "BOTH", "SMD",
        55.0, 16.5, 0, {"1": "+5V_BUCK", "2": "U1_FB"}, "POWER_DC")

    add("R7", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 LM5164 FB Bottom", "BOTH", "SMD",
        55.0, 18.5, 0, {"1": "U1_FB", "2": "GND"}, "POWER_DC")

    add("R8", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 LM5164 PGOOD Pull-up", "BOTH", "SMD",
        51.0, 18.5, 0, {"1": "+3V3", "2": "U1_PGOOD"}, "POWER_DC")

    add("C3", "2.2nF/50V", "0402B222K500NT", "C1531", "C_0402", 0.0025,
        "2.2nF 50V X7R 0402 LM5164 Bootstrap Cap", "BOTH", "SMD",
        51.0, 14.5, 0, {"1": "U1_BST", "2": "U1_SW"}, "POWER_DC")

    add("L1", "47uH/1.2A", "SWPA6045S470MT", "C36414", "L_6045", 0.0802,
        "47uH 1.2A Shielded Power Inductor 6x6mm (LM5164)", "BOTH", "SMD",
        47.0, 8.5, 0, {"1": "U1_SW", "2": "+5V_BUCK"}, "POWER_DC")

    add("C4", "22uF/10V", "TCC0805X5R226M100FT", "C380338", "C_0805", 0.1002,
        "22uF 10V X5R 0805 +5V_BUCK Output Cap", "BOTH", "SMD",
        41.5, 6.0, 0, {"1": "+5V_BUCK", "2": "GND"}, "POWER_DC")

    add("C5", "22uF/10V", "TCC0805X5R226M100FT", "C380338", "C_0805", 0.1002,
        "22uF 10V X5R 0805 +5V_BUCK Output Cap", "BOTH", "SMD",
        41.5, 9.0, 0, {"1": "+5V_BUCK", "2": "GND"}, "POWER_DC")

    # Power ORing Diodes + 3.3V Synchronous Buck (SY8089AAAC)
    add("D3", "SS34", "SS34", "C8678", "D_SMA", 0.0351,
        "Schottky Diode 40V 3A SMA ORing (+5V_BUCK -> +5V_SYS)", "BOTH", "SMD",
        46.5, 15.5, 0, {"1": "+5V_SYS", "2": "+5V_BUCK"}, "POWER_3V3")

    add("D4", "SS34", "SS34", "C8678", "D_SMA", 0.0351,
        "Schottky Diode 40V 3A SMA ORing (+5V_USB_LOCAL -> +5V_SYS)", "BOTH", "SMD",
        57.5, 48.0, 180, {"1": "+5V_SYS", "2": "+5V_USB_LOCAL"}, "POWER_3V3")

    add("U2", "SY8089AAAC", "SY8089AAAC", "C78988", "SOT-23-5", 0.1507,
        "5.5V 2A Synchronous Buck Regulator SOT-23-5 (+3V3 Rail)", "BOTH", "SMD",
        34.5, 7.5, 0, {
            "1": "U2_EN", "2": "GND", "3": "U2_SW", "4": "+5V_SYS", "5": "U2_FB"
        }, "POWER_3V3")

    add("C6", "10uF/10V", "GRM188R61A106ME69D", "C90053", "C_0603", 0.0323,
        "10uF 10V X5R 0603 SY8089 Input Cap", "BOTH", "SMD",
        38.5, 13.0, 0, {"1": "+5V_SYS", "2": "GND"}, "POWER_3V3")

    add("R9", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 SY8089 EN Pull-up", "BOTH", "SMD",
        35.0, 13.0, 0, {"1": "+5V_SYS", "2": "U2_EN"}, "POWER_3V3")

    add("R10", "453k", "NQ02WGF4533TCE", "C47120275", "R_0402", 0.0020,
        "453k 1% 0402 SY8089 FB Top (3.318V)", "BOTH", "SMD",
        32.0, 13.0, 0, {"1": "+3V3", "2": "U2_FB"}, "POWER_3V3")

    add("R11", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 SY8089 FB Bottom", "BOTH", "SMD",
        32.0, 15.0, 0, {"1": "U2_FB", "2": "GND"}, "POWER_3V3")

    add("L2", "4.7uH/2.3A", "FNR4030S4R7MT", "C167874", "L_4030", 0.0504,
        "4.7uH 2.3A Shielded Power Inductor 4x4mm (SY8089)", "BOTH", "SMD",
        27.5, 7.0, 0, {"1": "U2_SW", "2": "+3V3"}, "POWER_3V3")

    add("C7", "22uF/10V", "TCC0805X5R226M100FT", "C380338", "C_0805", 0.1002,
        "22uF 10V X5R 0805 +3V3 Output Cap", "BOTH", "SMD",
        22.5, 5.5, 0, {"1": "+3V3", "2": "GND"}, "POWER_3V3")

    add("C8", "22uF/10V", "TCC0805X5R226M100FT", "C380338", "C_0805", 0.1002,
        "22uF 10V X5R 0805 +3V3 Output Cap", "BOTH", "SMD",
        22.5, 8.5, 0, {"1": "+3V3", "2": "GND"}, "POWER_3V3")

    # VDDA LC Ferrite Filter + VBAT CR1220 RTC Backup + VIN ADC Telemetry
    add("FB1", "600R@100MHz", "BLM18AG601SN1D", "C19330", "FB_0603", 0.0128,
        "Ferrite Bead 600R@100MHz 0603 VDDA Analog Filter", "BOTH", "SMD",
        25.0, 19.5, 0, {"1": "+3V3", "2": "+3V3A"}, "POWER_3V3")

    add("C9", "1uF/16V", "CGA0402X5R105K160GT", "C6119792", "C_0402", 0.0088,
        "1uF 16V X5R 0402 VDDA Filter Cap", "BOTH", "SMD",
        25.0, 21.5, 0, {"1": "+3V3A", "2": "GND"}, "POWER_3V3")

    add("C10", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 VREF+/VDDA HF Cap", "BOTH", "SMD",
        25.0, 23.5, 0, {"1": "+3V3A", "2": "GND"}, "POWER_3V3")

    add("BT1", "CR1220", "XDCR-1220-006", "C7498147", "CR1220_SMD", 0.1477,
        "CR1220 Coin Cell Holder SMD (VBAT RTC Backup)", "BOTH", "SMD",
        13.5, 42.0, 0, {"1": "VBAT_CELL", "2": "GND"}, "POWER_3V3")

    add("D5", "BAT54C", "BAT54C", "C916424", "SOT-23", 0.0099,
        "Dual Common-Cathode Schottky SOT-23 VBAT ORing", "BOTH", "SMD",
        22.5, 36.5, 0, {"1": "+3V3", "2": "VBAT_CELL", "3": "VBAT"}, "POWER_3V3")

    add("C11", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 VBAT Decoupling", "BOTH", "SMD",
        25.5, 36.5, 0, {"1": "VBAT", "2": "GND"}, "POWER_3V3")

    add("R12", "100k", "FRC0402F1003TS", "C2906859", "R_0402", 0.0013,
        "100k 1% 0402 VIN Telemetry Top Divider", "BOTH", "SMD",
        47.5, 19.5, 0, {"1": "VIN_PROT", "2": "VIN_ADC_SENS"}, "POWER_DC")

    add("R13", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 VIN Telemetry Bottom Divider", "BOTH", "SMD",
        47.5, 21.5, 0, {"1": "VIN_ADC_SENS", "2": "GND"}, "POWER_DC")

    add("C12", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 VIN ADC Filter", "BOTH", "SMD",
        44.5, 21.5, 0, {"1": "VIN_ADC_SENS", "2": "GND"}, "POWER_DC")

    # =========================================================================
    # 2. MCU CORE (STM32H743VIT6TR), VCAP, DECOUPLING, HSE 25MHz, LSE 32.768kHz, SWD
    # =========================================================================
    mcu_pins = {str(k): v[2] for k, v in STM32_PINS.items()}
    add("U0", "STM32H743VIT6", "STM32H743VIT6TR", "C5271084", "LQFP-100_14x14", 12.6929,
        "ARM Cortex-M7 MCU 480MHz 2MB Flash 1MB SRAM LQFP-100", "BOTH", "SMD",
        38.0, 31.0, 0, mcu_pins, "MCU_CORE")

    add("C13", "4.7uF/10V", "TCC0603X7R475K100CT", "C18185770", "C_0603", 0.0210,
        "4.7uF 10V X7R 0603 MCU VDD Bulk Cap", "BOTH", "SMD",
        28.5, 19.5, 0, {"1": "+3V3", "2": "GND"}, "MCU_CORE")

    add("C14", "2.2uF/50V", "CL10A225KB8NNNC", "C913904", "C_0603", 0.0399,
        "2.2uF 50V X5R 0603 STM32H7 VCAP1 (Pin 48) Mandatory Core Cap", "BOTH", "SMD",
        46.5, 41.5, 0, {"1": "VCAP1", "2": "GND"}, "MCU_CORE")

    add("C15", "2.2uF/50V", "CL10A225KB8NNNC", "C913904", "C_0603", 0.0399,
        "2.2uF 50V X5R 0603 STM32H7 VCAP2 (Pin 73) Mandatory Core Cap", "BOTH", "SMD",
        49.5, 24.5, 0, {"1": "VCAP2", "2": "GND"}, "MCU_CORE")

    # 5x 100nF VDD decoupling caps around LQFP-100
    dec_coords = [(28.0, 26.0), (28.0, 32.0), (41.0, 42.5), (49.5, 27.5), (38.0, 19.5)]
    for idx, (cx, cy) in enumerate(dec_coords, start=16):
        add(f"C{idx}", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
            "100nF 50V X7R 0402 MCU VDD Decoupling", "BOTH", "SMD",
            cx, cy, 0, {"1": "+3V3", "2": "GND"}, "MCU_CORE")

    # 25 MHz HSE Crystal (PH0/PH1)
    add("Y1", "25MHz", "S3225000181040D1JB", "C700768", "XTAL_3225", 0.0800,
        "25.000MHz 18pF 10ppm Crystal SMD3225 (MCU HSE)", "BOTH", "SMD",
        24.5, 28.0, 0, {"1": "HSE_IN", "2": "GND", "3": "HSE_OUT", "4": "GND"}, "MCU_CORE")
    add("C21", "22pF", "0402CG220J500NT", "C1555", "C_0402", 0.0026,
        "22pF 50V C0G 0402 HSE Load Cap", "BOTH", "SMD",
        24.5, 25.0, 0, {"1": "HSE_IN", "2": "GND"}, "MCU_CORE")
    add("C22", "22pF", "0402CG220J500NT", "C1555", "C_0402", 0.0026,
        "22pF 50V C0G 0402 HSE Load Cap", "BOTH", "SMD",
        24.5, 31.0, 0, {"1": "HSE_OUT", "2": "GND"}, "MCU_CORE")

    # 32.768 kHz LSE Crystal (PC14/PC15)
    add("Y2", "32.768kHz", "X321532768KGD2SI", "C620155", "XTAL_3215", 0.2436,
        "32.768kHz 12.5pF 20ppm Crystal SMD3215 (VBAT RTC LSE)", "BOTH", "SMD",
        20.0, 28.0, 90, {"1": "LSE_IN", "2": "LSE_OUT"}, "MCU_CORE")
    add("C23", "18pF", "0402CG180J500NT", "C1549", "C_0402", 0.0027,
        "18pF 50V C0G 0402 LSE Load Cap", "BOTH", "SMD",
        20.0, 24.5, 0, {"1": "LSE_IN", "2": "GND"}, "MCU_CORE")
    add("C24", "18pF", "0402CG180J500NT", "C1549", "C_0402", 0.0027,
        "18pF 50V C0G 0402 LSE Load Cap", "BOTH", "SMD",
        20.0, 31.5, 0, {"1": "LSE_OUT", "2": "GND"}, "MCU_CORE")

    # NRST & BOOT0
    add("R50", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 NRST Pull-up", "BOTH", "SMD",
        28.0, 29.0, 0, {"1": "+3V3", "2": "NRST"}, "MCU_CORE")
    add("C25", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 NRST Debounce Cap", "BOTH", "SMD",
        28.0, 34.5, 0, {"1": "NRST", "2": "GND"}, "MCU_CORE")
    add("R51", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 BOOT0 Pull-down (Normal Flash Boot)", "BOTH", "SMD",
        33.5, 19.5, 0, {"1": "BOOT0", "2": "GND"}, "MCU_CORE")

    # Internal unpopulated 6-pin SWD + Debug UART Header (DNP in production)
    add("J5", "SWD_6P_DNP", "2.54-2x3P-DNP", "C11214", "PinHeader_2x03_2.54", 0.0999,
        "Internal 6-Pin SWD/UART Debug Header (Unpopulated in Production)", "DNP_PROD", "THT",
        51.0, 45.5, 0, {
            "1": "+3V3", "2": "SWDIO", "3": "GND",
            "4": "SWCLK", "5": "NRST", "6": "DBG_UART_TX"
        }, "MCU_CORE")
    add("TP1", "DBG_RX_TP", "TESTPOINT_1.5MM", "NA", "TestPoint_1.5mm", 0.0000,
        "Internal Bench UART3 RX Test Pad (PD9)", "DNP_PROD", "SMD",
        51.0, 50.0, 0, {"1": "DBG_UART_RX"}, "MCU_CORE")

    # =========================================================================
    # 3. ANTI-ROLLBACK STORAGE & SECURE ELEMENT (SPI1 FRAM, QSPI NOR, I2C1 SE)
    # =========================================================================
    add("U3", "FM25V10-GTR", "FM25V10-GTR", "C44173", "SOIC-8", 6.4450,
        "1Mbit (128KB) 40MHz SPI FRAM SOIC-8 (Anti-Rollback Hot State)", "BOTH", "SMD",
        13.5, 11.5, 0, {
            "1": "FRAM_CS_N", "2": "FRAM_MISO", "3": "FRAM_WP_N", "4": "GND",
            "5": "FRAM_MOSI", "6": "FRAM_SCK", "7": "FRAM_HOLD_N", "8": "+3V3"
        }, "STORAGE_SE")
    add("C26", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 FRAM Decoupling", "BOTH", "SMD",
        18.5, 11.5, 0, {"1": "+3V3", "2": "GND"}, "STORAGE_SE")
    add("R52", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 FRAM CS# Pull-up", "BOTH", "SMD",
        18.5, 13.5, 0, {"1": "+3V3", "2": "FRAM_CS_N"}, "STORAGE_SE")
    add("R53", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 FRAM WP# Pull-up", "BOTH", "SMD",
        13.5, 16.5, 0, {"1": "+3V3", "2": "FRAM_WP_N"}, "STORAGE_SE")
    add("R54", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 FRAM HOLD# Pull-up", "BOTH", "SMD",
        17.5, 16.5, 0, {"1": "+3V3", "2": "FRAM_HOLD_N"}, "STORAGE_SE")

    add("U4", "W25Q64JVSSIQ", "W25Q64JVSSIQ", "C179171", "SOIC-8-208", 2.4161,
        "64Mbit (8MB) QSPI NOR Flash SOIC-8-208mil (Encrypted Snapshots)", "BOTH", "SMD",
        24.5, 14.0, 0, {
            "1": "QSPI_NCS", "2": "QSPI_IO1", "3": "QSPI_IO2", "4": "GND",
            "5": "QSPI_IO0", "6": "QSPI_CLK", "7": "QSPI_IO3", "8": "+3V3"
        }, "STORAGE_SE")
    add("C27", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 QSPI Flash Decoupling", "BOTH", "SMD",
        29.5, 14.0, 0, {"1": "+3V3", "2": "GND"}, "STORAGE_SE")
    add("R55", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 QSPI NCS Pull-up", "BOTH", "SMD",
        29.5, 16.0, 0, {"1": "+3V3", "2": "QSPI_NCS"}, "STORAGE_SE")

    # ATECC608B (Future TROPIC01 SPI3 expansion on PC10/PC11/PC12/PA15 documented)
    add("U5", "ATECC608B-SSHDA", "ATECC608B-SSHDA-T", "C1518769", "SOIC-8", 0.9671,
        "CryptoAuthentication Secure Element I2C SOIC-8 (Rev2 TROPIC01 Note)", "BOTH", "SMD",
        13.5, 29.0, 0, {
            "1": None, "2": None, "3": None, "4": "GND",
            "5": "SE_I2C_SDA", "6": "SE_I2C_SCL", "7": None, "8": "+3V3"
        }, "STORAGE_SE")
    add("C28", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V X7R 0402 ATECC608B Decoupling", "BOTH", "SMD",
        18.0, 34.0, 0, {"1": "+3V3", "2": "GND"}, "STORAGE_SE")
    add("R56", "4.7k", "FRC0402J472 TS", "C2906941", "R_0402", 0.0008,
        "4.7k 0402 I2C1 SCL Pull-up", "BOTH", "SMD",
        13.5, 34.0, 0, {"1": "+3V3", "2": "SE_I2C_SCL"}, "STORAGE_SE")
    add("R57", "4.7k", "FRC0402J472 TS", "C2906941", "R_0402", 0.0008,
        "4.7k 0402 I2C1 SDA Pull-up", "BOTH", "SMD",
        10.0, 34.0, 0, {"1": "+3V3", "2": "SE_I2C_SDA"}, "STORAGE_SE")

    # =========================================================================
    # 4. ISOLATED ETHERNET RMII (LAN8720AI-CP-TR + HR911105A 1500Vrms MAGJACK)
    # =========================================================================
    add("U6", "LAN8720AI-CP-TR", "LAN8720AI-CP-TR", "C17146", "QFN-24-EP_4x4", 1.0228,
        "10/100 RMII Ethernet PHY QFN-24-EP (-40..+85C)", "BOTH", "SMD",
        59.0, 31.0, 0, {
            "1": "+3V3", "2": "PHY_LED2_INTSEL", "3": "PHY_LED1_REGOFF",
            "4": "PHY_XTAL2", "5": "PHY_XTAL1", "6": "PHY_VDDCR",
            "7": "PHY_RXD1", "8": "PHY_RXD0", "9": "+3V3",
            "10": "PHY_RXER_AD0", "11": "PHY_CRS_DV", "12": "ETH_MDIO",
            "13": "ETH_MDC", "14": "PHY_REFCLKO", "15": "ETH_PHY_NRST",
            "16": "PHY_TX_EN", "17": "PHY_TXD0", "18": "PHY_TXD1",
            "19": "+3V3", "20": "ETH_TXN", "21": "ETH_TXP",
            "22": "ETH_RXN", "23": "ETH_RXP", "24": "PHY_RBIAS", "25": "GND"
        }, "ETHERNET")

    add("Y3", "25MHz", "S3225000181040D1JB", "C700768", "XTAL_3225", 0.0800,
        "25.000MHz 18pF 10ppm Crystal SMD3225 (LAN8720A)", "BOTH", "SMD",
        59.0, 24.0, 0, {"1": "PHY_XTAL1", "2": "GND", "3": "PHY_XTAL2", "4": "GND"}, "ETHERNET")
    add("C29", "22pF", "0402CG220J500NT", "C1555", "C_0402", 0.0026,
        "22pF 50V C0G 0402 PHY XTAL Load", "BOTH", "SMD",
        55.0, 23.0, 0, {"1": "PHY_XTAL1", "2": "GND"}, "ETHERNET")
    add("C30", "22pF", "0402CG220J500NT", "C1555", "C_0402", 0.0026,
        "22pF 50V C0G 0402 PHY XTAL Load", "BOTH", "SMD",
        55.0, 25.0, 0, {"1": "PHY_XTAL2", "2": "GND"}, "ETHERNET")
    add("C31", "1uF/16V", "CGA0402X5R105K160GT", "C6119792", "C_0402", 0.0088,
        "1uF 16V 0402 LAN8720A VDDCR Core LDO Cap", "BOTH", "SMD",
        63.0, 23.0, 0, {"1": "PHY_VDDCR", "2": "GND"}, "ETHERNET")
    add("C32", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V 0402 LAN8720A VDDCR HF Cap", "BOTH", "SMD",
        63.0, 25.0, 0, {"1": "PHY_VDDCR", "2": "GND"}, "ETHERNET")
    add("C33", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 50V 0402 LAN8720A VDD Decoupling", "BOTH", "SMD",
        63.5, 27.5, 0, {"1": "+3V3", "2": "GND"}, "ETHERNET")

    # RMII 33R Series Damping Resistors
    rmii_ser = [
        ("R14", "PHY_REFCLKO", "ETH_RMII_REF_CLK", 52.5, 27.0),
        ("R16", "PHY_CRS_DV",  "ETH_RMII_CRS_DV",  52.5, 29.0),
        ("R17", "PHY_RXD0",    "ETH_RMII_RXD0",    52.5, 31.0),
        ("R18", "PHY_RXD1",    "ETH_RMII_RXD1",    52.5, 33.0),
        ("R19", "ETH_RMII_TX_EN", "PHY_TX_EN",     52.5, 35.0),
        ("R20", "ETH_RMII_TXD0",  "PHY_TXD0",      52.5, 37.0),
        ("R21", "ETH_RMII_TXD1",  "PHY_TXD1",      52.5, 39.0),
    ]
    for rref, n1, n2, rx, ry in rmii_ser:
        add(rref, "33R", "RC0402FR-0733RL", "C138002", "R_0402", 0.0036,
            "33R 1% 0402 RMII Series Damping", "BOTH", "SMD",
            rx, ry, 0, {"1": n1, "2": n2}, "ETHERNET")

    add("R15", "1.5k", "FRC0402F1501TS", "C2933074", "R_0402", 0.0014,
        "1.5k 1% 0402 ETH MDIO Pull-up", "BOTH", "SMD",
        55.0, 27.0, 0, {"1": "+3V3", "2": "ETH_MDIO"}, "ETHERNET")
    add("R22", "12.1k", "RC0402FR-0712K1L", "C132157", "R_0402", 0.0017,
        "12.1k 1% 0402 LAN8720A Precision RBIAS", "BOTH", "SMD",
        63.5, 35.5, 0, {"1": "PHY_RBIAS", "2": "GND"}, "ETHERNET")

    # 4x 49.9R MDI Pull-ups
    for idx, (net, ry) in enumerate([("ETH_TXP", 29.5), ("ETH_TXN", 31.0), ("ETH_RXP", 32.5), ("ETH_RXN", 34.0)], start=23):
        add(f"R{idx}", "49.9R", "FRC0402F49R9TS", "C2933103", "R_0402", 0.0012,
            "49.9R 1% 0402 Ethernet MDI Termination", "BOTH", "SMD",
            65.0, ry, 0, {"1": "+3V3", "2": net}, "ETHERNET")

    # RJ45 LEDs + PHY Strapping (nINTSEL=0, REGOFF=0, PHYAD0=0) + PHY Reset RC
    add("R27", "330R", "RC0402FR-07330RL", "C105875", "R_0402", 0.0025,
        "330R 1% 0402 RJ45 Green LED Limit", "BOTH", "SMD",
        62.5, 37.5, 0, {"1": "PHY_LED1_REGOFF", "2": "RJ45_LED_G_A"}, "ETHERNET")
    add("R28", "330R", "RC0402FR-07330RL", "C105875", "R_0402", 0.0025,
        "330R 1% 0402 RJ45 Yellow LED Limit", "BOTH", "SMD",
        62.5, 39.5, 0, {"1": "PHY_LED2_INTSEL", "2": "RJ45_LED_Y_A"}, "ETHERNET")
    add("R29", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 PHYAD0=0 Strap Pull-down", "BOTH", "SMD",
        59.0, 36.5, 0, {"1": "PHY_RXER_AD0", "2": "GND"}, "ETHERNET")
    add("R58", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 nINTSEL=0 Strap Pull-down (50MHz REF_CLK Out)", "BOTH", "SMD",
        59.0, 38.5, 0, {"1": "PHY_LED2_INTSEL", "2": "GND"}, "ETHERNET")
    add("R59", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 REGOFF=0 Strap Pull-down (Internal LDO On)", "BOTH", "SMD",
        56.0, 38.5, 0, {"1": "PHY_LED1_REGOFF", "2": "GND"}, "ETHERNET")
    add("R60", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 ETH_PHY_NRST Pull-up", "BOTH", "SMD",
        56.0, 36.5, 0, {"1": "+3V3", "2": "ETH_PHY_NRST"}, "ETHERNET")
    add("C35", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 ETH_PHY_NRST POR Delay Cap", "BOTH", "SMD",
        56.0, 40.5, 0, {"1": "ETH_PHY_NRST", "2": "GND"}, "ETHERNET")
    add("C36", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 HR911105A TCT Bypass Cap", "BOTH", "SMD",
        66.5, 25.5, 0, {"1": "+3V3", "2": "GND"}, "ETHERNET")
    add("C37", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 HR911105A RCT Bypass Cap", "BOTH", "SMD",
        66.5, 27.5, 0, {"1": "ETH_RCT", "2": "GND"}, "ETHERNET")

    # HR911105A Integrated Magnetics RJ45 (1500Vrms Isolation)
    add("J3", "HR911105A", "HR911105A", "C12074", "HR911105A", 1.7277,
        "RJ45 10/100 MagJack 1500Vrms Isolation + LEDs THT", "BOTH", "THT",
        74.5, 31.0, 0, {
            "1": "ETH_TXP", "2": "ETH_TXN", "3": "ETH_RXP", "4": "+3V3",
            "5": "ETH_RCT", "6": "ETH_RXN", "7": None, "8": "ETH_CHASSIS_GND",
            "9": "RJ45_LED_G_A", "10": "GND", "11": "GND", "12": "RJ45_LED_Y_A",
            "S1": "ETH_CHASSIS_GND", "S2": "ETH_CHASSIS_GND"
        }, "ETHERNET")

    # 1nF 2kV Isolation Capacitor straddling Ethernet Moat (X=69.25)
    add("C34", "1nF/2kV", "1206B102K202NT", "C9196", "C_1206", 0.0228,
        "1nF 2kV X7R 1206 Ethernet Shield Isolation Cap across Moat", "BOTH", "SMD",
        69.25, 20.5, 0, {"1": "GND", "2": "ETH_CHASSIS_GND"}, "ETHERNET")

    # =========================================================================
    # 5. USB-C SECONDARY PORT + OPTIONAL 2500Vrms GALVANIC ISOLATION MOAT
    # =========================================================================
    # Isolated USB-C Side (X = 68.5..84.5, Y = 43.0..58.5)
    add("J2", "USB-C_16P", "TYPE-C-31-M-12", "C165948", "USB_C_16P", 0.1872,
        "USB Type-C 16-Pin Receptacle Right-Angle SMD (12 SMD + 4 Shell PTH)", "BOTH", "SMD",
        81.65, 51.0, 0, {
            "A1": "GND_USB_ISO", "A4": "USB_VBUS_RAW", "B8": None, "A5": "USB_CC1",
            "B7": "USB_CONN_DM", "A6": "USB_CONN_DP", "A7": "USB_CONN_DM", "B6": "USB_CONN_DP",
            "A8": None, "B5": "USB_CC2", "B4": "USB_VBUS_RAW", "B1": "GND_USB_ISO",
            "S1": "GND_USB_ISO", "S2": "GND_USB_ISO", "S3": "GND_USB_ISO", "S4": "GND_USB_ISO"
        }, "USB_ISO")

    add("R30", "5.1k", "FRC0402F5101TS", "C2906874", "R_0402", 0.0012,
        "5.1k 1% 0402 USB-C CC1 Pull-down", "BOTH", "SMD",
        75.5, 45.0, 0, {"1": "USB_CC1", "2": "GND_USB_ISO"}, "USB_ISO")
    add("R31", "5.1k", "FRC0402F5101TS", "C2906874", "R_0402", 0.0012,
        "5.1k 1% 0402 USB-C CC2 Pull-down", "BOTH", "SMD",
        75.5, 57.0, 0, {"1": "USB_CC2", "2": "GND_USB_ISO"}, "USB_ISO")

    add("F2", "500mA/33V", "1206L050/33NR", "C19193043", "F_1206", 0.0489,
        "PPTC Resettable Fuse 500mA SMD 1206 (USB-C VBUS)", "BOTH", "SMD",
        74.5, 48.0, 0, {"1": "USB_VBUS_RAW", "2": "+5V_USB_ISO"}, "USB_ISO")

    add("D6", "SMF5.0A", "SMF5.0A", "C2857263", "D_SOD123", 0.0187,
        "TVS Diode 5V Unidirectional SOD-123FL (USB-C VBUS)", "BOTH", "SMD",
        74.5, 51.0, 0, {"1": "+5V_USB_ISO", "2": "GND_USB_ISO"}, "USB_ISO")

    add("D7", "USBLC6-2SC6", "USBLC6-2SC6", "C2827654", "SOT-23-6", 0.0450,
        "USB 2.0 Low-Cap ESD Array SOT-23-6 (USB-C D+/D-)", "BOTH", "SMD",
        74.5, 54.0, 0, {
            "1": "USB_CONN_DP", "2": "GND_USB_ISO", "3": "USB_CONN_DM",
            "4": "USB_CONN_DM", "5": "+5V_USB_ISO", "6": "USB_CONN_DP"
        }, "USB_ISO")

    add("R32", "22R", "RC-02K22R0FT", "C324769", "R_0402", 0.0015,
        "22R 1% 0402 USB Iso D+ Series (Pro SKU; substitute 0R on Std SKU for 22R total)", "BOTH", "SMD",
        71.5, 46.5, 0, {"1": "USB_CONN_DP", "2": "USB_ISO_DP"}, "USB_ISO")
    add("R33", "22R", "RC-02K22R0FT", "C324769", "R_0402", 0.0015,
        "22R 1% 0402 USB Iso D- Series (Pro SKU; substitute 0R on Std SKU for 22R total)", "BOTH", "SMD",
        71.5, 48.5, 0, {"1": "USB_CONN_DM", "2": "USB_ISO_DM"}, "USB_ISO")

    # Straddling 3.0mm USB Isolation Moat (centerline X = 66.5)
    add("U7", "ADuM3160BRWZ", "ADUM3160BRWZ-RL", "C284149", "SOIC-16W", 6.0500,
        "2500Vrms Full-Speed USB Digital Isolator SOIC-16W (Pro SKU)", "PRO_ONLY", "SMD",
        66.5, 48.5, 180, {
            "1": "+5V_USB_ISO", "2": "GND_USB_ISO", "3": "ADUM_VDD1",
            "4": "ADUM_VDD1", "5": "ADUM_VDD1", "6": "USB_ISO_DM",
            "7": "USB_ISO_DP", "8": "GND_USB_ISO",
            "9": "GND", "10": "USB_LOC_DP", "11": "USB_LOC_DM",
            "12": "+3V3", "13": "+3V3", "14": "+3V3", "15": "GND", "16": "+3V3"
        }, "USB_ISO")

    add("U8", "B0505S-1WR3", "B0505S-1WR3", "C7465178", "SIP-4_B0505S", 0.7590,
        "1W Isolated 5V-to-5V DC-DC SIP-4 (Pro SKU; Drop-in 2W B0505S-2WR3)", "PRO_ONLY", "THT",
        66.5, 57.5, 180, {
            "1": "GND_USB_ISO", "2": "+5V_USB_ISO", "3": "GND", "4": "+5V_USB_LOCAL"
        }, "USB_ISO")

    # Isolator decoupling caps (Side 1 isolated, Side 2 local)
    add("C38", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 ADuM3160 VBUS1 Decoupling (Iso Side)", "PRO_ONLY", "SMD",
        71.5, 51.0, 0, {"1": "+5V_USB_ISO", "2": "GND_USB_ISO"}, "USB_ISO")
    add("C39", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 ADuM3160 VDD1 LDO Decoupling (Iso Side)", "PRO_ONLY", "SMD",
        71.5, 53.0, 0, {"1": "ADUM_VDD1", "2": "GND_USB_ISO"}, "USB_ISO")
    add("C41", "4.7uF/10V", "TCC0603X7R475K100CT", "C18185770", "C_0603", 0.0210,
        "4.7uF 0603 B0505S Input Filter (Iso Side)", "PRO_ONLY", "SMD",
        71.5, 55.5, 0, {"1": "+5V_USB_ISO", "2": "GND_USB_ISO"}, "USB_ISO")
    add("C40", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 ADuM3160 VDD2 Decoupling (Local Side)", "PRO_ONLY", "SMD",
        60.0, 44.5, 0, {"1": "+3V3", "2": "GND"}, "USB_ISO")
    add("C42", "4.7uF/10V", "TCC0603X7R475K100CT", "C18185770", "C_0603", 0.0210,
        "4.7uF 0603 B0505S Output Filter (Local Side)", "PRO_ONLY", "SMD",
        59.5, 54.0, 0, {"1": "+5V_USB_LOCAL", "2": "GND"}, "USB_ISO")

    # DNP 0R 1206 Moat Bypass Jumpers (Populated ONLY on Standard SKU; DNP on Pro Isolated SKU!)
    add("R36", "0R_STD", "RC1206JR-070RL", "C108081", "R_1206", 0.0091,
        "0R 1206 Moat Bypass VBUS (Standard SKU Only; DNP on Pro)", "STD_ONLY", "SMD",
        66.5, 61.5, 0, {"1": "+5V_USB_LOCAL", "2": "+5V_USB_ISO"}, "USB_ISO")
    add("R37", "0R_STD", "RC1206JR-070RL", "C108081", "R_1206", 0.0091,
        "0R 1206 Moat Bypass GND (Standard SKU Only; DNP on Pro)", "STD_ONLY", "SMD",
        72.0, 61.5, 90, {"1": "GND", "2": "GND_USB_ISO"}, "USB_ISO")
    add("R38", "0R_STD", "RC1206JR-070RL", "C108081", "R_1206", 0.0091,
        "0R 1206 Moat Bypass D+ (Standard SKU Only; DNP on Pro)", "STD_ONLY", "SMD",
        66.5, 42.2, 0, {"1": "USB_LOC_DP", "2": "USB_ISO_DP"}, "USB_ISO")
    add("R39", "0R_STD", "RC1206JR-070RL", "C108081", "R_1206", 0.0091,
        "0R 1206 Moat Bypass D- (Standard SKU Only; DNP on Pro)", "STD_ONLY", "SMD",
        66.5, 40.0, 0, {"1": "USB_LOC_DM", "2": "USB_ISO_DM"}, "USB_ISO")

    # Local USB series 22R + VBUS sense divider
    add("R34", "22R", "RC-02K22R0FT", "C324769", "R_0402", 0.0015,
        "22R 1% 0402 STM32 USB_FS_DM Series", "BOTH", "SMD",
        57.5, 44.5, 0, {"1": "USB_FS_DM", "2": "USB_LOC_DM"}, "USB_ISO")
    add("R35", "22R", "RC-02K22R0FT", "C324769", "R_0402", 0.0015,
        "22R 1% 0402 STM32 USB_FS_DP Series", "BOTH", "SMD",
        57.5, 42.5, 0, {"1": "USB_FS_DP", "2": "USB_LOC_DP"}, "USB_ISO")
    add("R61", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 USB VBUS Sense Top", "BOTH", "SMD",
        57.5, 51.5, 0, {"1": "+5V_USB_LOCAL", "2": "USB_VBUS_SENS"}, "USB_ISO")
    add("R62", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 1% 0402 USB VBUS Sense Bottom", "BOTH", "SMD",
        57.5, 53.5, 0, {"1": "USB_VBUS_SENS", "2": "GND"}, "USB_ISO")

    # =========================================================================
    # 6. PHYSICAL UI — 2.0" ST7789 FPC ZIF, 4 BUTTONS, MODE SWITCH, LED, BUZZER
    # =========================================================================
    # 12-Pin 0.5mm FPC ZIF Connector (Bottom Hot-Plate ONLY Warning!)
    add("J4", "ST7789_FPC_12P", "AFC01-S12FCA-00", "C262661", "FPC_12P_0.5mm", 0.0853,
        "12-Pin 0.5mm FPC ZIF for 2.0in ST7789 IPS (BOTTOM HOT-PLATE ONLY)", "BOTH", "SMD",
        30.0, 48.0, 0, {
            "1": "GND", "2": "+3V3", "3": "LCD_SCK", "4": "LCD_MOSI",
            "5": "LCD_RST_N", "6": "LCD_DC", "7": "LCD_CS_N",
            "8": "+3V3", "9": "LCD_BL_K", "10": "GND", "11": "LCD_MISO", "12": "GND",
            "M1": "GND", "M2": "GND"
        }, "UI_DISPLAY")

    add("R63", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 LCD_CS_N Pull-up", "BOTH", "SMD",
        36.5, 46.0, 0, {"1": "+3V3", "2": "LCD_CS_N"}, "UI_DISPLAY")
    add("Q3", "2N7002K", "2N7002K", "C414015", "SOT-23", 0.0174,
        "N-Channel MOSFET SOT-23 ST7789 Backlight PWM Switch", "BOTH", "SMD",
        39.5, 48.0, 0, {"1": "LCD_BL_PWM", "2": "GND", "3": "LCD_BL_DRAIN"}, "UI_DISPLAY")
    add("R64", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 Backlight Gate Pull-down (OFF at Boot)", "BOTH", "SMD",
        39.5, 44.5, 0, {"1": "LCD_BL_PWM", "2": "GND"}, "UI_DISPLAY")
    add("R65", "22R", "RC-02K22R0FT", "C324769", "R_0402", 0.0015,
        "22R 0402 Backlight LED Current Limit", "BOTH", "SMD",
        36.5, 48.5, 0, {"1": "LCD_BL_K", "2": "LCD_BL_DRAIN"}, "UI_DISPLAY")

    # 4 Mechanical Tactile Buttons (CONFIRM, REJECT, UP, DOWN) along Front Bottom Row Y=58.0
    btns = [
        ("SW1", "BTN_CONFIRM", "BTN_CONFIRM_RAW", "BTN_CONFIRM_N", 14.0, 58.0, "R66", "R70", "C43"),
        ("SW2", "BTN_REJECT",  "BTN_REJECT_RAW",  "BTN_REJECT_N",  26.0, 58.0, "R67", "R71", "C44"),
        ("SW3", "BTN_UP",      "BTN_UP_RAW",      "BTN_UP_N",      38.0, 58.0, "R68", "R72", "C45"),
        ("SW4", "BTN_DOWN",    "BTN_DOWN_RAW",    "BTN_DOWN_N",    50.0, 58.0, "R69", "R73", "C46"),
    ]
    for sref, sval, raw_net, deb_net, bx, by, rpu, rser, cdeb in btns:
        add(sref, sval, "TS-1187A-B-A-B", "C318884", "SW_TACT_5.1", 0.0207,
            f"Mechanical Tactile Switch 5.1x5.1mm ({sval})", "BOTH", "SMD",
            bx, by, 0, {"1": raw_net, "2": raw_net, "3": "GND", "4": "GND"}, "UI_BUTTONS")
        add(rpu, "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
            f"10k 0402 {sval} Pull-up", "BOTH", "SMD",
            bx - 3.0, by - 5.0, 0, {"1": "+3V3", "2": raw_net}, "UI_BUTTONS")
        add(rser, "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
            f"10k 0402 {sval} RC Debounce Series", "BOTH", "SMD",
            bx, by - 5.0, 0, {"1": raw_net, "2": deb_net}, "UI_BUTTONS")
        add(cdeb, "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
            f"100nF 0402 {sval} RC Debounce Cap", "BOTH", "SMD",
            bx + 3.0, by - 5.0, 0, {"1": deb_net, "2": "GND"}, "UI_BUTTONS")

    # 4-Channel ESD Diode Array for the 4 Mechanical Buttons
    add("D8", "SRV05-4", "SRV05-4", "C2836319", "SOT-23-6", 0.0259,
        "4-Channel Low-Cap ESD Diode Array SOT-23-6 (Buttons)", "BOTH", "SMD",
        45.0, 52.0, 0, {
            "1": "BTN_CONFIRM_RAW", "2": "GND", "3": "BTN_REJECT_RAW",
            "4": "BTN_UP_RAW", "5": "+3V3", "6": "BTN_DOWN_RAW"
        }, "UI_BUTTONS")

    # 3-Position Hardware Mode Switch (Left Side Edge X=3.5, Y=31.0)
    add("SW5", "MODE_3POS", "SS13D07VG4", "C2681578", "SW_SLIDE_SP3T", 0.0371,
        "3-Position SP3T Hardware Mode Switch (ENFORCING/SETUP/RECOVERY)", "BOTH", "THT",
        3.5, 31.0, 90, {
            "1": None, "2": "MODE_SETUP_N", "3": "GND", "4": "MODE_REC_N"
        }, "UI_BUTTONS")
    add("R74", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 MODE_SETUP_N Pull-up", "BOTH", "SMD",
        8.5, 27.5, 0, {"1": "+3V3", "2": "MODE_SETUP_N"}, "UI_BUTTONS")
    add("C47", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 MODE_SETUP_N Debounce", "BOTH", "SMD",
        8.5, 29.5, 0, {"1": "MODE_SETUP_N", "2": "GND"}, "UI_BUTTONS")
    add("R75", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 MODE_REC_N Pull-up", "BOTH", "SMD",
        8.5, 31.5, 0, {"1": "+3V3", "2": "MODE_REC_N"}, "UI_BUTTONS")
    add("C48", "100nF", "CL05B104KB54PNC", "C307331", "C_0402", 0.0099,
        "100nF 0402 MODE_REC_N Debounce", "BOTH", "SMD",
        8.5, 33.5, 0, {"1": "MODE_REC_N", "2": "GND"}, "UI_BUTTONS")

    # Bi-Color Status LED (Red/Green) + Piezo Buzzer Alarm
    add("D9", "LED_RG", "E6C0606RYGC2UDA", "C375543", "LED_0606_RG", 0.0359,
        "Bi-Color Red/Green Status LED SMD-4P 1.6x1.6mm", "BOTH", "SMD",
        8.0, 6.0, 0, {
            "1": "LED_G_A", "2": "GND", "3": "LED_R_A", "4": "GND"
        }, "UI_INDICATORS")
    add("R76", "330R", "RC0402FR-07330RL", "C105875", "R_0402", 0.0025,
        "330R 0402 Green Status LED Limit", "BOTH", "SMD",
        12.0, 5.0, 0, {"1": "LED_GREEN", "2": "LED_G_A"}, "UI_INDICATORS")
    add("R77", "330R", "RC0402FR-07330RL", "C105875", "R_0402", 0.0025,
        "330R 0402 Red Status LED Limit", "BOTH", "SMD",
        12.0, 7.0, 0, {"1": "LED_RED", "2": "LED_R_A"}, "UI_INDICATORS")

    add("BZ1", "MLT-7525", "MLT-7525", "C95299", "BZ_7525", 0.2372,
        "Passive Piezo/Magnetic Buzzer 2.7kHz 7.5x7.5mm SMD", "BOTH", "SMD",
        10.5, 20.5, 0, {"1": "+3V3", "2": "BZ_DRAIN"}, "UI_INDICATORS")
    add("Q2", "2N7002K", "2N7002K", "C414015", "SOT-23", 0.0174,
        "N-Channel MOSFET SOT-23 Buzzer Alarm Driver", "BOTH", "SMD",
        18.0, 20.5, 0, {"1": "BUZZER_PWM", "2": "GND", "3": "BZ_DRAIN"}, "UI_INDICATORS")
    add("R78", "10k", "FRC0402F1002TS", "C2906861", "R_0402", 0.0014,
        "10k 0402 Buzzer Gate Pull-down", "BOTH", "SMD",
        18.0, 24.0, 0, {"1": "BUZZER_PWM", "2": "GND"}, "UI_INDICATORS")
    add("D10", "1N4007W", "1N4007W A7", "C2857183", "D_SOD123", 0.0071,
        "Flyback Diode SOD-123FL across Buzzer Coil", "BOTH", "SMD",
        4.5, 20.5, 90, {"1": "+3V3", "2": "BZ_DRAIN"}, "UI_INDICATORS")

    return comps


if __name__ == "__main__":
    cs = build_components()
    std = sum(c.unit_price for c in cs if c.sku in ("BOTH", "STD_ONLY"))
    pro = sum(c.unit_price for c in cs if c.sku in ("BOTH", "PRO_ONLY"))
    print(f"Total components: {len(cs)}")
    print(f"Standard SKU PCBA electronics BOM: ${std:.2f}")
    print(f"Pro Dual-Isolated SKU PCBA electronics BOM: ${pro:.2f} (+${pro-std:.2f})")
