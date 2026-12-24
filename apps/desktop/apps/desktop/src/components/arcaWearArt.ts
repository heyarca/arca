// The drawings for Arca's wardrobe, as plain data so a test (or a preview script) can read them
// without a browser. Every part is drawn on the same 512 x 512 canvas as the character art, for the
// default pose: head dome top near (255, 90), eyes near (203, 257) and (346, 252), lap at the lower right.
// A part is one `Shape`; `g` groups nest. Colors are literal because accessories keep their own
// colors in light and dark (the character is the thing that changes color, not the hat).

export type Shape = { tag: "path" | "circle" | "ellipse" | "rect" | "g"; attrs: Record<string, string | number>; kids?: Shape[] };
const s = (tag: Shape["tag"], attrs: Shape["attrs"], kids?: Shape[]): Shape => ({ tag, attrs, ...(kids ? { kids } : {}) });
const path = (d: string, attrs: Shape["attrs"] = {}) => s("path", { d, ...attrs });
const circle = (cx: number, cy: number, r: number, attrs: Shape["attrs"] = {}) => s("circle", { cx, cy, r, ...attrs });
const rect = (x: number, y: number, width: number, height: number, rx: number, attrs: Shape["attrs"] = {}) => s("rect", { x, y, width, height, rx, ...attrs });
const group = (transform: string, kids: Shape[]) => s("g", { transform }, kids);

const INK = "#1d1f24";
const WHITE = "#fbf8f2";

export const HATS = ["none", "beanie", "cap", "crown", "party", "bow"] as const;
export const GLASSES = ["none", "round", "shades", "goggles"] as const;
export const HELD = ["none", "coffee", "book", "flower", "capsule"] as const;
export const BADGES = ["none", "sky", "meadow", "dusk", "city", "spark"] as const;
export type HatId = (typeof HATS)[number];
export type GlassesId = (typeof GLASSES)[number];
export type HeldId = (typeof HELD)[number];
export type BadgeId = (typeof BADGES)[number];

export const HAT_ART: Record<Exclude<HatId, "none">, Shape[]> = {
  beanie: [group("translate(0 22) rotate(-5 255 110)", [
    path("M158 132 C158 62 205 34 258 34 C311 34 356 62 356 132 Z", { fill: "#3b6fd8" }),
    path("M200 44 C206 80 206 108 200 132 M258 34 L258 132 M316 44 C310 80 310 108 316 132", { fill: "none", stroke: "#2d58b0", "stroke-width": 5, "stroke-linecap": "round" }),
    rect(148, 118, 218, 38, 19, { fill: "#8fb0f2" }),
    path("M170 132 H344 M170 142 H344", { stroke: "#6d93e0", "stroke-width": 4, "stroke-linecap": "round" }),
    circle(258, 30, 22, { fill: WHITE }),
  ])],
  cap: [group("translate(0 20) rotate(-5 255 110)", [
    path("M166 134 C166 70 208 46 262 46 C316 46 352 74 354 134 Z", { fill: "#2c3139" }),
    path("M262 46 L262 134", { stroke: "#3d444e", "stroke-width": 5 }),
    path("M318 120 C372 108 426 120 440 144 C396 156 346 152 318 142 Z", { fill: "#ff6000" }),
    rect(158, 124, 196, 20, 10, { fill: "#232830" }),
    circle(262, 48, 9, { fill: "#ff6000" }),
  ])],
  crown: [group("translate(0 22) rotate(-5 255 110)", [
    path("M170 134 L162 62 L208 96 L256 44 L304 96 L350 62 L342 134 Z", { fill: "#f6c945", stroke: "#d9a521", "stroke-width": 6, "stroke-linejoin": "round" }),
    rect(166, 118, 180, 22, 11, { fill: "#f6c945", stroke: "#d9a521", "stroke-width": 5 }),
    circle(256, 128, 8, { fill: "#ff6000" }), circle(212, 128, 6, { fill: "#4a8af7" }), circle(300, 128, 6, { fill: "#4a8af7" }),
    circle(162, 60, 8, { fill: "#fff3b8" }), circle(256, 42, 8, { fill: "#fff3b8" }), circle(350, 60, 8, { fill: "#fff3b8" }),
  ])],
  party: [group("translate(0 26) rotate(-8 255 110)", [
    path("M206 138 L252 6 L304 138 Z", { fill: "#ed77ac" }),
    path("M222 100 L292 100 M232 72 L276 72 M214 124 L300 124", { stroke: "#fff3b8", "stroke-width": 9, "stroke-linecap": "round" }),
    path("M198 142 C230 132 282 132 312 142", { fill: "none", stroke: "#f6c945", "stroke-width": 9, "stroke-linecap": "round" }),
    circle(252, 8, 15, { fill: "#f6c945" }),
  ])],
  bow: [group("rotate(8 378 108)", [
    path("M378 108 C346 70 322 84 330 110 C336 132 362 126 378 108 Z", { fill: "#ed77ac" }),
    path("M378 108 C410 70 436 84 428 110 C422 132 396 126 378 108 Z", { fill: "#ed77ac" }),
    path("M350 100 C344 108 346 114 352 118 M406 100 C412 108 410 114 404 118", { fill: "none", stroke: "#d9588f", "stroke-width": 4, "stroke-linecap": "round" }),
    circle(378, 110, 13, { fill: "#d9588f" }),
  ])],
};

export const GLASSES_ART: Record<Exclude<GlassesId, "none">, Shape[]> = {
  round: [
    circle(203, 258, 54, { fill: "#ffffff", "fill-opacity": 0.14, stroke: INK, "stroke-width": 9 }),
    circle(346, 252, 48, { fill: "#ffffff", "fill-opacity": 0.14, stroke: INK, "stroke-width": 9 }),
    path("M255 250 C268 238 282 238 296 248", { fill: "none", stroke: INK, "stroke-width": 8, "stroke-linecap": "round" }),
    path("M150 250 L112 236 M394 244 L428 232", { fill: "none", stroke: INK, "stroke-width": 8, "stroke-linecap": "round" }),
    path("M178 232 C186 222 198 218 210 220", { fill: "none", stroke: "#ffffff", "stroke-opacity": 0.55, "stroke-width": 6, "stroke-linecap": "round" }),
  ],
  shades: [
    path("M148 232 H262 C262 280 240 304 205 304 C168 304 148 276 148 232 Z", { fill: INK, stroke: INK, "stroke-width": 8, "stroke-linejoin": "round" }),
    path("M298 226 H394 C394 272 376 296 346 296 C314 296 298 270 298 226 Z", { fill: INK, stroke: INK, "stroke-width": 8, "stroke-linejoin": "round" }),
    path("M262 238 C272 230 286 230 298 236", { fill: "none", stroke: INK, "stroke-width": 9, "stroke-linecap": "round" }),
    path("M148 238 L114 226 M394 230 L430 220", { fill: "none", stroke: INK, "stroke-width": 8, "stroke-linecap": "round" }),
    path("M166 248 L188 248 M314 242 L332 242", { stroke: "#ffffff", "stroke-opacity": 0.35, "stroke-width": 7, "stroke-linecap": "round" }),
  ],
  goggles: [
    path("M56 244 C120 210 400 196 470 232", { fill: "none", stroke: "#2c3139", "stroke-width": 20, "stroke-linecap": "round" }),
    circle(203, 258, 56, { fill: "#8fe6f0", "fill-opacity": 0.28, stroke: "#ff6000", "stroke-width": 15 }),
    circle(346, 252, 50, { fill: "#8fe6f0", "fill-opacity": 0.28, stroke: "#ff6000", "stroke-width": 15 }),
    rect(254, 236, 44, 18, 9, { fill: "#ff6000" }),
    path("M172 228 C180 218 192 214 204 216", { fill: "none", stroke: "#ffffff", "stroke-opacity": 0.6, "stroke-width": 7, "stroke-linecap": "round" }),
  ],
};

export const HELD_ART: Record<Exclude<HeldId, "none">, Shape[]> = {
  coffee: [group("rotate(-6 384 420)", [
    path("M424 410 C452 404 456 446 426 448", { fill: "none", stroke: WHITE, "stroke-width": 10, "stroke-linecap": "round" }),
    path("M350 386 H426 L416 462 C414 476 402 484 388 484 H368 C354 484 344 476 342 462 Z", { fill: WHITE, stroke: "#d8d0c4", "stroke-width": 4, "stroke-linejoin": "round" }),
    path("M346 414 H430 L426 440 H350 Z", { fill: "#8a5a3a" }),
    path("M368 372 C358 356 378 350 368 334 M390 372 C380 356 400 350 390 334", { fill: "none", stroke: "#ffffff", "stroke-opacity": 0.8, "stroke-width": 7, "stroke-linecap": "round" }),
  ])],
  book: [group("rotate(8 386 424)", [
    rect(336, 388, 98, 74, 9, { fill: "#4a8af7" }),
    rect(346, 394, 82, 62, 5, { fill: WHITE }),
    path("M387 394 V456", { stroke: "#c9c2b6", "stroke-width": 4 }),
    path("M354 410 H380 M354 422 H378 M396 410 H420 M396 422 H418", { stroke: "#b9b1a4", "stroke-width": 4, "stroke-linecap": "round" }),
    path("M366 388 V420 L376 412 L386 420 V388", { fill: "#ff6000" }),
  ])],
  flower: [group("rotate(6 388 420)", [
    path("M388 478 C386 452 390 432 392 410", { fill: "none", stroke: "#3f9d63", "stroke-width": 9, "stroke-linecap": "round" }),
    path("M392 452 C412 440 424 446 430 458 C414 462 400 460 392 452 Z", { fill: "#3f9d63" }),
    circle(392, 372, 20, { fill: "#ed77ac" }), circle(420, 396, 20, { fill: "#ed77ac" }), circle(364, 396, 20, { fill: "#ed77ac" }),
    circle(374, 424, 20, { fill: "#ed77ac" }), circle(410, 424, 20, { fill: "#ed77ac" }),
    circle(392, 404, 17, { fill: "#f6c945" }),
  ])],
  capsule: [group("rotate(-10 388 426)", [
    circle(388, 426, 44, { fill: WHITE, stroke: INK, "stroke-width": 7 }),
    path("M344 426 A44 44 0 0 1 432 426 Z", { fill: "#4a8af7", stroke: INK, "stroke-width": 7, "stroke-linejoin": "round" }),
    path("M344 426 H432", { stroke: INK, "stroke-width": 8 }),
    circle(388, 426, 13, { fill: WHITE, stroke: INK, "stroke-width": 7 }),
    path("M362 398 C368 390 376 386 384 385", { fill: "none", stroke: "#ffffff", "stroke-opacity": 0.7, "stroke-width": 6, "stroke-linecap": "round" }),
  ])],
};

/** A stage behind the character: a soft gradient (CSS) plus a little scenery (100 x 100 canvas, drawn behind the pet). */
export const BADGE_ART: Record<Exclude<BadgeId, "none">, { from: string; to: string; art: Shape[] }> = {
  sky: { from: "#d9ecff", to: "#a9d0fb", art: [
    path("M8 74 C8 66 18 62 24 66 C28 58 42 58 46 66 C54 64 60 70 58 76 Z", { fill: "#ffffff", "fill-opacity": 0.85 }),
    path("M62 34 C62 28 70 25 75 28 C78 22 90 23 92 30 C98 30 100 38 94 40 H64 C60 40 60 36 62 34 Z", { fill: "#ffffff", "fill-opacity": 0.8 }),
  ] },
  meadow: { from: "#dff3d4", to: "#9fd69a", art: [
    path("M-4 82 C20 68 44 70 62 78 C78 66 92 68 104 74 V104 H-4 Z", { fill: "#6fbb73" }),
    path("M-4 92 C24 82 52 86 70 90 C84 84 96 86 104 90 V104 H-4 Z", { fill: "#52a15a" }),
    circle(20, 84, 3, { fill: "#ed77ac" }), circle(74, 88, 3, { fill: "#f6c945" }), circle(48, 90, 3, { fill: "#ffffff" }),
  ] },
  dusk: { from: "#f5c9b8", to: "#9a86d8", art: [
    circle(78, 26, 12, { fill: "#fff3d0", "fill-opacity": 0.95 }),
    circle(84, 22, 11, { fill: "#a58fdf" }),
    circle(18, 22, 1.8, { fill: "#ffffff" }), circle(34, 12, 1.4, { fill: "#ffffff" }), circle(52, 24, 1.6, { fill: "#ffffff" }),
  ] },
  city: { from: "#3b4a78", to: "#1f2744", art: [
    path("M0 100 V70 H12 V56 H26 V74 H36 V48 H50 V66 H60 V58 H74 V72 H86 V54 H100 V100 Z", { fill: "#151b33" }),
    path("M16 62 h3 M16 68 h3 M40 56 h3 M40 64 h3 M42 72 h3 M64 66 h3 M90 62 h3 M90 70 h3", { stroke: "#f6c945", "stroke-width": 2, "stroke-linecap": "round" }),
    circle(80, 22, 2, { fill: "#ffffff" }), circle(22, 28, 1.6, { fill: "#ffffff" }), circle(56, 14, 1.6, { fill: "#ffffff" }),
  ] },
  spark: { from: "#fff0b8", to: "#f8c36a", art: [
    path("M20 24 L23 33 L32 36 L23 39 L20 48 L17 39 L8 36 L17 33 Z", { fill: "#ffffff", "fill-opacity": 0.9 }),
    path("M80 62 L82 68 L88 70 L82 72 L80 78 L78 72 L72 70 L78 68 Z", { fill: "#ffffff", "fill-opacity": 0.9 }),
    path("M78 18 L80 23 L85 25 L80 27 L78 32 L76 27 L71 25 L76 23 Z", { fill: "#ffffff", "fill-opacity": 0.8 }),
  ] },
};
