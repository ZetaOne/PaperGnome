/** Handwriting model shared by PDF pages and notebook pages.
 *  Points are in "surface units": PDF points (y up) on PDF pages, notebook points (y down) in notebooks.
 *  The caller supplies the mapping to screen pixels. */

export type InkTool = "pen" | "marker" | "eraser" | "lasso" | "line" | "arrow" | "rect" | "ellipse";
export type ShapeKind = "line" | "arrow" | "rect" | "ellipse";

export interface Stroke {
  /** pen | marker (translucent, wide) | a shape */
  t: "pen" | "marker" | ShapeKind;
  /** CSS colour (#rrggbb) */
  c: string;
  /** base width in surface units */
  w: number;
  /** flat [x, y, pressure, x, y, pressure, …]; shapes store two points */
  p: number[];
}

export const INK_COLORS = ["#1e1e1e", "#1a5fb4", "#c01c28", "#26a269", "#9141ac", "#e66100"];
export const INK_WIDTHS = [{ id: 0.8, label: "Fine" }, { id: 1.6, label: "Medium" }, { id: 3.2, label: "Bold" }];
export const NOTEBOOK_W = 595;
export const NOTEBOOK_H = 842;
export const RULE_GAP = 24; // notebook line spacing (pt)

export type ToPx = (x: number, y: number) => [number, number];

export const isShape = (t: string): t is ShapeKind => t === "line" || t === "arrow" || t === "rect" || t === "ellipse";

/** The polyline a stroke draws (shapes expanded), in surface units. */
export function polyline(s: Stroke): [number, number, number][] {
  const pts: [number, number, number][] = [];
  if (!isShape(s.t)) {
    for (let i = 0; i + 2 < s.p.length; i += 3) pts.push([s.p[i], s.p[i + 1], s.p[i + 2]]);
    return pts;
  }
  const [x1, y1, , x2, y2] = s.p;
  if (s.t === "line" || s.t === "arrow") return [[x1, y1, 0.5], [x2, y2, 0.5]];
  if (s.t === "rect") return [[x1, y1, 0.5], [x2, y1, 0.5], [x2, y2, 0.5], [x1, y2, 0.5], [x1, y1, 0.5]];
  const cx = (x1 + x2) / 2, cy = (y1 + y2) / 2, rx = Math.abs(x2 - x1) / 2, ry = Math.abs(y2 - y1) / 2;
  for (let i = 0; i <= 48; i++) {
    const a = (i / 48) * Math.PI * 2;
    pts.push([cx + rx * Math.cos(a), cy + ry * Math.sin(a), 0.5]);
  }
  return pts;
}

/** Arrow-head lines for an arrow stroke, in surface units. */
export function arrowHead(s: Stroke): [number, number][][] {
  const [x1, y1, , x2, y2] = s.p;
  const ang = Math.atan2(y2 - y1, x2 - x1);
  const len = Math.max(6, s.w * 6);
  const a = (d: number): [number, number] => [x2 - len * Math.cos(ang + d), y2 - len * Math.sin(ang + d)];
  return [[a(0.45), [x2, y2]], [a(-0.45), [x2, y2]]];
}

const widthAt = (s: Stroke, pressure: number) =>
  s.t === "marker" ? s.w * 5 : isShape(s.t) ? s.w : s.w * (0.35 + 1.3 * Math.min(1, Math.max(0.05, pressure || 0.5)));

/** Draw one stroke. `k` = screen pixels per surface unit. */
export function drawStroke(ctx: CanvasRenderingContext2D, s: Stroke, toPx: ToPx, k: number) {
  const pts = polyline(s);
  if (!pts.length) return;
  ctx.save();
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.strokeStyle = s.c;
  ctx.fillStyle = s.c;
  if (s.t === "marker") ctx.globalAlpha = 0.35;
  if (pts.length === 1) {
    const [px, py] = toPx(pts[0][0], pts[0][1]);
    ctx.beginPath();
    ctx.arc(px, py, (widthAt(s, pts[0][2]) * k) / 2, 0, Math.PI * 2);
    ctx.fill();
  } else if (s.t === "pen") {
    // Variable width: short quadratic segments between midpoints.
    let [prevX, prevY] = toPx(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length; i++) {
      const [cx, cy] = toPx(pts[i - 1][0], pts[i - 1][1]);
      const [nx, ny] = toPx(pts[i][0], pts[i][1]);
      const mx = (cx + nx) / 2, my = (cy + ny) / 2;
      ctx.beginPath();
      ctx.lineWidth = widthAt(s, (pts[i - 1][2] + pts[i][2]) / 2) * k;
      ctx.moveTo(prevX, prevY);
      ctx.quadraticCurveTo(cx, cy, mx, my);
      ctx.stroke();
      [prevX, prevY] = [mx, my];
    }
    const [lx, ly] = toPx(pts[pts.length - 1][0], pts[pts.length - 1][1]);
    ctx.beginPath();
    ctx.moveTo(prevX, prevY);
    ctx.lineTo(lx, ly);
    ctx.stroke();
  } else {
    ctx.lineWidth = widthAt(s, 0.5) * k;
    ctx.beginPath();
    pts.forEach(([x, y], i) => {
      const [px, py] = toPx(x, y);
      if (i) ctx.lineTo(px, py); else ctx.moveTo(px, py);
    });
    ctx.stroke();
    if (s.t === "arrow") {
      for (const seg of arrowHead(s)) {
        ctx.beginPath();
        seg.forEach(([x, y], i) => {
          const [px, py] = toPx(x, y);
          if (i) ctx.lineTo(px, py); else ctx.moveTo(px, py);
        });
        ctx.stroke();
      }
    }
  }
  ctx.restore();
}

function distToSeg(px: number, py: number, ax: number, ay: number, bx: number, by: number) {
  const dx = bx - ax, dy = by - ay;
  const l2 = dx * dx + dy * dy;
  const t = l2 ? Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / l2)) : 0;
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

/** True if the point (surface units) touches the stroke within `r`. */
export function hitStroke(s: Stroke, x: number, y: number, r: number) {
  const pts = polyline(s);
  const rr = r + widthAt(s, 1) / 2;
  if (pts.length === 1) return Math.hypot(x - pts[0][0], y - pts[0][1]) < rr;
  for (let i = 1; i < pts.length; i++) {
    if (distToSeg(x, y, pts[i - 1][0], pts[i - 1][1], pts[i][0], pts[i][1]) < rr) return true;
  }
  return false;
}

export function pointInPolygon(x: number, y: number, poly: [number, number][]) {
  let inside = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i], [xj, yj] = poly[j];
    if ((yi > y) !== (yj > y) && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

/** Most of the stroke's points lie inside the lasso. */
export function inLasso(s: Stroke, poly: [number, number][]) {
  const pts = polyline(s);
  const inside = pts.filter(([x, y]) => pointInPolygon(x, y, poly)).length;
  return pts.length > 0 && inside / pts.length >= 0.6;
}

export function bounds(strokes: Stroke[]): [number, number, number, number] | null {
  let x1 = Infinity, y1 = Infinity, x2 = -Infinity, y2 = -Infinity;
  for (const s of strokes) for (const [x, y] of polyline(s)) {
    x1 = Math.min(x1, x); y1 = Math.min(y1, y); x2 = Math.max(x2, x); y2 = Math.max(y2, y);
  }
  return x1 === Infinity ? null : [x1, y1, x2, y2];
}

export function moved(s: Stroke, dx: number, dy: number): Stroke {
  const p = s.p.slice();
  for (let i = 0; i + 1 < p.length; i += 3) { p[i] += dx; p[i + 1] += dy; }
  return { ...s, p };
}

/** Drop points closer than `min` to the previous one (keeps files small). */
export function simplify(p: number[], min: number): number[] {
  if (p.length <= 6) return p;
  const out = [p[0], p[1], p[2]];
  for (let i = 3; i + 2 < p.length; i += 3) {
    const lx = out[out.length - 3], ly = out[out.length - 2];
    if (Math.hypot(p[i] - lx, p[i + 1] - ly) >= min || i + 3 >= p.length) out.push(p[i], p[i + 1], p[i + 2]);
  }
  return out.map((v) => Math.round(v * 100) / 100);
}
