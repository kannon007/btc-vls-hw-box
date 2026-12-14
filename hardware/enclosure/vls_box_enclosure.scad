// ============================================================================
// BTC VLS Hardware Box (Rev 1.0) — Parametric OpenSCAD Enclosure
// License: CERN-OHL-S v2
//
// Worst-Case Positive PCB Tolerance Design:
//   Nominal PCB:    85.00 x 65.00 x 1.60 mm (corner radius 2.00 mm)
//   Worst-case PCB: 85.10 x 65.10 x 1.72 mm (+0.10 mm outline, 1.72 mm thick)
//   Inner pocket:   85.80 x 65.80 mm (+0.35 mm radial clearance over worst-case!)
//   Z PCB bay:      1.90 mm (+0.18 mm clearance above worst-case 1.72 mm PCB!)
//
// Coordinate frame matches KiCad PCB with Y_cad = BOARD_H - Y_kicad (origin at
// nominal PCB bottom-left corner [0, 0]; Z=0 is bottom exterior of enclosure).
// ============================================================================

part = "assembly"; // "assembly" | "bottom" | "lid" | "buttons" | "exploded"
$fn = 48;

// --- Nominal & Worst-Case Positive PCB Dimensions (mm) ---
pcb_nom_w = 85.00;
pcb_nom_h = 65.00;
pcb_nom_t = 1.60;
pcb_corner_r = 2.00;

pcb_max_w = 85.10;          // +0.10 mm worst-case positive outline tolerance
pcb_max_h = 65.10;          // +0.10 mm worst-case positive outline tolerance
pcb_max_t = 1.72;           // 1.72 mm worst-case positive thickness tolerance

// --- Positive Clearances over Worst-Case PCB ---
pocket_xy_clr = 0.35;       // Per-side clearance beyond worst-case +0.10 mm PCB
pcb_z_clr = 0.18;           // Vertical clearance above worst-case 1.72 mm PCB
cutout_xy_clr = 0.80;       // Per-side clearance around edge connectors
cutout_z_clr = 0.60;        // Vertical clearance above connector housings

// --- Derived Enclosure Geometry ---
wall_t = 2.40;
floor_t = 2.20;
lid_t = 2.40;
standoff_h = 4.00;          // Under-PCB clearance for THT pins (HR911105A, J1, U8, SW5)
pcb_z0 = floor_t + standoff_h;              // 6.20 mm (PCB bottom face)
pcb_z1_max = pcb_z0 + pcb_max_t;            // 7.92 mm (worst-case PCB top face)
lid_clamp_z = pcb_z1_max + pcb_z_clr;       // 8.10 mm (lid hold-down boss bottom)

// Tallest component above PCB is HR911105A RJ45 (13.50 mm) -> top = 7.92 + 13.50 = 21.42 mm
inner_top_z = 23.00;                        // 1.58 mm headroom above RJ45 at worst-case PCB!
outer_h = inner_top_z + lid_t;              // 25.40 mm total enclosure height
split_z = 14.50;                            // Bottom/Lid stepped lip parting plane

inner_w = pcb_max_w + 2 * pocket_xy_clr;    // 85.80 mm
inner_h = pcb_max_h + 2 * pocket_xy_clr;    // 65.80 mm
outer_w = inner_w + 2 * wall_t;             // 90.60 mm
outer_h_y = inner_h + 2 * wall_t;           // 70.60 mm
outer_r = 4.20;

// Offset from PCB nominal origin (0,0) to enclosure inner origin
x_off = -(inner_w - pcb_nom_w) / 2;         // -0.40 mm
y_off = -(inner_h - pcb_nom_h) / 2;         // -0.40 mm

// --- Canonical PCB Coordinates from hardware/pcb/board_geometry.json ---
mounting_holes = [
    [4.0,  4.0],
    [81.0, 4.0],
    [4.0,  61.0],
    [81.0, 61.0]
];

// Rear edge (X = 85.0) connectors: [y_cad, width, height_above_pcb]
j1_dc   = [51.5,  9.0,  7.4];   // WJ15EDGRC-3.81-02P PCB Header 3.81mm 2-pin DC 6-36V
j3_rj45 = [36.5, 16.0, 13.5];   // HR911105A 1500Vrms RJ45 MagJack
j2_usbc = [14.0,  9.0,  3.3];   // TYPE-C-31-M-12 USB-C

// Left edge (X = 0.0) mode lock switch: [y_cad, width, height_above_pcb]
sw5_mode = [34.0, 12.6, 4.8];   // SS13D07VG4 3-Pos ENF/SET/REC

// 4 Front Physical Tactile Buttons (TS-1187A, switch height 1.5mm): [x, y_cad]
buttons_xy = [
    [14.0, 7.0],  // SW1 CONFIRM
    [26.0, 7.0],  // SW2 REJECT
    [38.0, 7.0],  // SW3 UP
    [50.0, 7.0]   // SW4 DOWN
];

// 2.0" ST7789 IPS Display Module (lid-mounted landscape above MCU; strictly clear of all 4 M3 bosses, LED, BZ1 & buttons!)
disp_cx = 36.0;
disp_cy = 34.5;
disp_active_w = 41.4;
disp_active_h = 31.2;
disp_mod_w = 51.8;   // 51.0 mm module + 0.4 mm per-side clearance
disp_mod_h = 36.6;   // 35.8 mm module + 0.4 mm per-side clearance

// Bi-Color Status LED (D9) & Piezo Buzzer (BZ1) — strictly outside display module retention frame!
led_xy = [8.2, 59.8];
bz_xy  = [16.5, 59.5];

// Captive plunger geometry constants (vertical free play <= 0.25mm — zero rattle when inverted!)
plunger_bore_d = 6.6;
plunger_pocket_d = 8.8;
plunger_flange_d = 8.2;
plunger_flange_h = 1.0;
plunger_flange_z0 = 21.80;      // Sits 0.20mm below lid ceiling/pocket stop (inner_top_z = 23.00mm)
plunger_pocket_z0 = 21.60;      // Underside pocket in top lid captures flange cleanly
plunger_pocket_h = 1.40;        // Pocket spans Z = 21.60..23.00mm (0.20mm free travel above flange top 22.80mm!)

// --- Geometry Helpers ---
module rounded_rect(w, h, r) {
    hull() {
        translate([r, r])         circle(r=r);
        translate([w - r, r])     circle(r=r);
        translate([r, h - r])     circle(r=r);
        translate([w - r, h - r]) circle(r=r);
    }
}

module outer_footprint() {
    translate([x_off - wall_t, y_off - wall_t])
        rounded_rect(outer_w, outer_h_y, outer_r);
}

module inner_footprint() {
    translate([x_off, y_off])
        rounded_rect(inner_w, inner_h, pcb_corner_r + pocket_xy_clr);
}

module lip_footprint() {
    translate([x_off - wall_t/2, y_off - wall_t/2])
        rounded_rect(inner_w + wall_t, inner_h + wall_t, pcb_corner_r + wall_t/2);
}

module edge_cutouts() {
    // J1: Wide DC 6-36V Terminal (Rear Wall X=85)
    translate([pcb_nom_w - 2.0, j1_dc[0] - (j1_dc[1]/2 + cutout_xy_clr), pcb_z0 - 0.3])
        cube([wall_t + 6.0, j1_dc[1] + 2*cutout_xy_clr, j1_dc[2] + pcb_max_t + cutout_z_clr + 0.3]);

    // J3: HR911105A Isolated RJ45 (Rear Wall X=85)
    translate([pcb_nom_w - 2.0, j3_rj45[0] - (j3_rj45[1]/2 + cutout_xy_clr), pcb_z0 - 0.3])
        cube([wall_t + 6.0, j3_rj45[1] + 2*cutout_xy_clr, j3_rj45[2] + pcb_max_t + cutout_z_clr + 0.3]);

    // J2: USB-C Receptacle (Rear Wall X=85, rounded stadium for cable overmold)
    translate([pcb_nom_w - 2.0, j2_usbc[0] - (j2_usbc[1]/2 + cutout_xy_clr), pcb_z0 + pcb_nom_t - 0.8])
        cube([wall_t + 6.0, j2_usbc[1] + 2*cutout_xy_clr, j2_usbc[2] + 1.8]);

    // SW5: 3-Position Hardware Mode Lock Switch (Left Wall X=0)
    translate([-wall_t - 3.0, sw5_mode[0] - (sw5_mode[1]/2 + 0.9), pcb_z0 + pcb_nom_t - 0.4])
        cube([wall_t + 6.0, sw5_mode[1] + 1.8, sw5_mode[2] + 1.4]);
}

// --- Part 1: Bottom Shell ---
module bottom_shell() {
    difference() {
        union() {
            // Outer shell up to split_z
            linear_extrude(height=split_z) outer_footprint();
            // Stepped tongue lip (+1.4mm) for dust/tamper seam
            translate([0, 0, split_z])
                linear_extrude(height=1.4)
                    difference() {
                        lip_footprint();
                        inner_footprint();
                    }
        }
        // Hollow interior cavity above floor_t
        translate([0, 0, floor_t])
            linear_extrude(height=split_z + 3.0) inner_footprint();

        // Rear & Left I/O cutouts
        edge_cutouts();

        // Countersunk M3 bottom screw pockets
        for (h = mounting_holes) {
            translate([h[0], h[1], -0.1]) cylinder(d=3.4, h=floor_t + standoff_h + 1.0);
            translate([h[0], h[1], -0.1]) cylinder(d=6.2, h=1.4);
        }
    }

    // 4x M3 PCB Support Standoffs (top precisely at pcb_z0 = 6.20mm)
    for (h = mounting_holes) {
        difference() {
            translate([h[0], h[1], floor_t - 0.1])
                cylinder(d=6.2, h=standoff_h + 0.1);
            translate([h[0], h[1], floor_t - 0.2])
                cylinder(d=3.4, h=standoff_h + 0.4);
        }
    }
}

// --- Part 2: Top Lid ---
module top_lid() {
    difference() {
        union() {
            // Upper shell from split_z to outer_h
            translate([0, 0, split_z])
                linear_extrude(height=outer_h - split_z) outer_footprint();
            // 4x Internal M3 threaded bosses stopping at lid_clamp_z (8.10mm -> +0.18mm above 1.72mm PCB!)
            for (h = mounting_holes) {
                translate([h[0], h[1], lid_clamp_z])
                    cylinder(d=6.0, h=inner_top_z - lid_clamp_z + 0.5);
            }
            // Internal bezel retention frame around 2.0" ST7789 IPS module
            translate([disp_cx - (disp_mod_w/2 + 1.6), disp_cy - (disp_mod_h/2 + 1.6), inner_top_z - 3.6])
                cube([disp_mod_w + 3.2, disp_mod_h + 3.2, 3.8]);
            // Internal captive button collar bosses (Z = 21.40..23.00mm) around each tactile plunger flange
            for (b = buttons_xy) {
                translate([b[0], b[1], plunger_pocket_z0 - 0.2])
                    cylinder(d=plunger_pocket_d + 2.4, h=inner_top_z - (plunger_pocket_z0 - 0.2) + 0.2);
            }
        }

        // Hollow interior cavity below inner_top_z
        translate([0, 0, split_z - 0.1])
            linear_extrude(height=inner_top_z - split_z + 0.1) inner_footprint();

        // Matching groove for stepped lip (+0.20mm fit clearance)
        translate([0, 0, split_z - 0.1])
            linear_extrude(height=1.65)
                offset(r=0.20) lip_footprint();

        // Edge connector upper clearances
        edge_cutouts();

        // M3 brass heat-set insert bores (Ø4.2mm) inside lid bosses
        for (h = mounting_holes) {
            translate([h[0], h[1], lid_clamp_z - 0.1])
                cylinder(d=4.2, h=8.0);
        }

        // 2.0" ST7789 IPS Display stepped pocket (internal) + clear viewing window (through lid)
        translate([disp_cx - disp_mod_w/2, disp_cy - disp_mod_h/2, inner_top_z - 3.8])
            cube([disp_mod_w, disp_mod_h, 4.0]);
        translate([disp_cx - disp_active_w/2, disp_cy - disp_active_h/2, inner_top_z - 1.0])
            cube([disp_active_w, disp_active_h, lid_t + 2.0]);

        // 4 Physical Tactile Button Plunger Bores (Ø6.6mm bore, Ø8.8mm internal captive pocket at Z=21.60..23.00mm)
        for (b = buttons_xy) {
            translate([b[0], b[1], inner_top_z - 1.0])
                cylinder(d=plunger_bore_d, h=lid_t + 2.0);
            translate([b[0], b[1], plunger_pocket_z0 - 0.3])
                cylinder(d=plunger_pocket_d, h=plunger_pocket_h + 0.3);
        }

        // Bi-color Status LED Lightpipe Bore (Ø3.2mm)
        translate([led_xy[0], led_xy[1], inner_top_z - 1.0])
            cylinder(d=3.2, h=lid_t + 2.0);

        // Piezo Buzzer Acoustic Vent Grille (3 slots directly above BZ1 at [16.5, 59.5], 100% in solid lid wall!)
        for (i = [-1, 0, 1]) {
            translate([bz_xy[0] + i * 2.0 - 0.50, bz_xy[1] - 2.4, inner_top_z - 1.0])
                cube([1.0, 4.8, lid_t + 2.0]);
        }

        // Recessed top-face markings (Brand centered cleanly above display, clear of LED & BZ1!)
        translate([46.0, 60.0, outer_h - 0.4])
            linear_extrude(height=0.6)
                text("BTC VLS", size=3.4, halign="center", valign="center", font="Liberation Sans:style=Bold");
    }
}

// --- Part 3: 4x Captive Mechanical Button Plungers (Zero-Rattle Design) ---
module button_plungers() {
    // Lower actuator post touches SW1-SW4 (Z = pcb_z1_max + 1.50 = 9.42mm) with +0.15mm clearance (Z0 = 9.57mm).
    // Captive Ø8.2mm flange sits at Z = 21.80..22.80mm directly underneath the lid ceiling (Z = 23.00mm) -> 0.20mm free play!
    plunger_z0 = pcb_z1_max + 1.65;                  // 9.57 mm
    post_h = plunger_flange_z0 - plunger_z0 + 0.2;   // reaches cleanly into captive flange
    cap_h = (outer_h + 1.50) - plunger_flange_z0;    // protrudes 1.50mm proud of lid top
    for (b = buttons_xy) {
        translate([b[0], b[1], 0]) {
            // Narrow lower actuator post (Ø4.4mm) down to tactile switch cap
            translate([0, 0, plunger_z0])
                cylinder(d=4.4, h=post_h);
            // Captive upper retention flange (Ø8.2mm inside Ø8.8mm lid pocket; cannot fall through Ø6.6mm bore!)
            translate([0, 0, plunger_flange_z0])
                cylinder(d=plunger_flange_d, h=plunger_flange_h);
            // Upper button stem/cap (Ø6.0mm gives 0.30mm radial slip clearance in Ø6.6mm bore)
            translate([0, 0, plunger_flange_z0])
                cylinder(d=6.0, h=cap_h);
        }
    }
}

// --- Reference Worst-Case PCB Ghost (for Assembly Visualization Only) ---
module pcb_worst_case_ghost() {
    color([0.1, 0.55, 0.25, 0.85])
        translate([-0.05, -0.05, pcb_z0])
            linear_extrude(height=pcb_max_t)
                rounded_rect(pcb_max_w, pcb_max_h, pcb_corner_r);
}

// --- Top-Level Part Selector ---
if (part == "bottom") {
    bottom_shell();
} else if (part == "lid") {
    top_lid();
} else if (part == "buttons") {
    button_plungers();
} else if (part == "exploded") {
    color([0.18, 0.20, 0.24]) bottom_shell();
    translate([0, 0, 12]) pcb_worst_case_ghost();
    color([0.85, 0.45, 0.10]) translate([0, 0, 26]) button_plungers();
    color([0.25, 0.28, 0.33]) translate([0, 0, 32]) top_lid();
} else {
    // Full assembly
    color([0.18, 0.20, 0.24]) bottom_shell();
    pcb_worst_case_ghost();
    color([0.85, 0.45, 0.10]) button_plungers();
    color([0.25, 0.28, 0.33, 0.90]) top_lid();
}
