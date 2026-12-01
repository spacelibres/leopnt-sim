import { dot } from "./flight-model.mjs";

// Projects the same scene meshes in browsers without a WebGL context.
export function canvasFlightPainter(canvas) {
  const context = canvas.getContext("2d");
  if (!context) throw Error("此浏览器无法创建 WebGL 或 Canvas 2D 画布。");

  const near = 0.03;
  const colors = new Map();
  const inset = document.createElement("canvas");
  let cachedInset;
  let eye, right, up, front, left, top, width, height;
  const color = (vertices, index, light = 1) => {
    const r = Math.round(255 * vertices[index + 3] * light);
    const g = Math.round(255 * vertices[index + 4] * light);
    const b = Math.round(255 * vertices[index + 5] * light);
    const key = (r << 16) | (g << 8) | b;
    if (!colors.has(key)) colors.set(key, `rgb(${r},${g},${b})`);
    return colors.get(key);
  };

  function draw(mesh, origin, basis, stretch, count, style) {
    const { vertices, mode } = mesh;
    const focal = height * 1.05;
    const cx = left + width / 2;
    const cy = top + height / 2;
    const delta = origin.map((value, i) => value - eye[i]);
    const transform = [right, up, front].map(axis => [
      dot(delta, axis),
      ...basis.map((direction, i) => dot(direction, axis) * stretch[i]),
    ]);
    const coordinates = index => transform.map(([o, a, b, c]) =>
      o + a * vertices[index] + b * vertices[index + 1] + c * vertices[index + 2]);
    const project = ([x, y, z]) => [cx + focal * x / z, cy - focal * y / z];
    const onCanvas = ([x, y]) => x >= left && x < left + width && y >= top && y < top + height;

    context.save();
    context.beginPath();
    context.rect(left, top, width, height);
    context.clip();
    if (mode === "points") {
      const radius = style.pointSize / 2;
      for (let i = 0; i < count * 9; i += 9) {
        const camera = coordinates(i);
        if (camera[2] <= near) continue;
        const point = project(camera);
        if (!onCanvas(point) || style.hiddenPoint?.(vertices.subarray(i, i + 3))) continue;
        const [x, y] = point;
        if (style.ring) {
          context.strokeStyle = color(vertices, i);
          context.beginPath();
          context.arc(x, y, radius, 0, 2 * Math.PI);
          context.stroke();
        } else {
          context.fillStyle = color(vertices, i);
          context.fillRect(x - radius, y - radius, radius * 2, radius * 2);
        }
      }
    } else if (mode === "lines") {
      const stroke = new Map();
      const clip = (p, q) => p.map((value, i) =>
        value + (q[i] - value) * (near - p[2]) / (q[2] - p[2]));
      for (let i = 0; i < count * 9; i += 18) {
        let a = coordinates(i);
        let b = coordinates(i + 9);
        if (a[2] <= near && b[2] <= near) continue;
        if (style.hiddenPoint?.(vertices.subarray(i, i + 3)) &&
            style.hiddenPoint(vertices.subarray(i + 9, i + 12))) continue;
        if (a[2] <= near) a = clip(a, b);
        if (b[2] <= near) b = clip(b, a);
        const key = color(vertices, i);
        if (!stroke.has(key)) stroke.set(key, new Path2D());
        const path = stroke.get(key);
        path.moveTo(...project(a));
        path.lineTo(...project(b));
      }
      for (const [ink, path] of stroke) {
        context.strokeStyle = ink;
        context.stroke(path);
      }
    } else {
      const faces = [];
      const lighting = basis.map(axis => dot(axis, [0.3, -0.4, 0.866]));
      for (let i = 0; i < count * 9; i += 27) {
        const points = [coordinates(i), coordinates(i + 9), coordinates(i + 18)];
        if (points.some(point => point[2] <= near)) continue;
        const depth = points.reduce((sum, point) => sum + point[2], 0);
        faces.push({ i, depth, points: points.map(project) });
      }
      faces.sort((a, b) => b.depth - a.depth);
      for (const { i, points } of faces) {
        const normal = vertices.subarray(i + 6, i + 9);
        const light = dot(normal, normal) < 0.1 ? 1 : 0.63 + 0.37 * Math.abs(dot(normal, lighting));
        context.fillStyle = color(vertices, i, light);
        context.beginPath();
        context.moveTo(...points[0]);
        context.lineTo(...points[1]);
        context.lineTo(...points[2]);
        context.fill();
      }
    }
    context.restore();
  }

  return {
    software: true,
    mesh: (vertices, mode) => ({ vertices, mode, count: vertices.length / 9 }),
    update(mesh, vertices) { mesh.vertices = vertices; },
    release() {},
    begin(x, bottom, w, h, inset) {
      left = x;
      top = canvas.height - bottom - h;
      width = w;
      height = h;
      context.clearRect(left, top, width, height);
      if (inset) {
        context.fillStyle = "#0b1b21";
        context.fillRect(left, top, width, height);
      }
    },
    resetViewport() {},
    snapshot(box, revision, render) {
      const x = Math.round(box.x);
      const y = canvas.height - Math.round(box.y) - Math.round(box.height);
      const w = Math.round(box.width);
      const h = Math.round(box.height);
      const key = [...revision, w, h];
      if (cachedInset && key.every((value, i) => value === cachedInset.key[i])) {
        context.drawImage(inset, x, y);
        return cachedInset.labels;
      }
      const labels = render();
      inset.width = w;
      inset.height = h;
      inset.getContext("2d").drawImage(canvas, x, y, w, h, 0, 0, w, h);
      cachedInset = { key, labels };
      return labels;
    },
    camera(position, horizontal, vertical, forward) {
      eye = position;
      right = horizontal;
      up = vertical;
      front = forward;
    },
    draw,
  };
}
