const windowUs = 30_000_000;
const maxGapUs = 150_000;
const axes = [
  ["roll", "#5ad9ff"],
  ["pitch", "#ffc470"],
  ["yaw", "#9ee394"],
];

export function attitudeHistory(canvas, values) {
  const ctx = canvas.getContext("2d");
  const points = [];
  let last;

  function draw() {
    const w = canvas.width, h = canvas.height;
    const left = 47, right = w - 14, top = 16, bottom = h - 33;
    const peak = points.reduce((p, sample) =>
      Math.max(p, Math.abs(sample.roll), Math.abs(sample.pitch), Math.abs(sample.yaw)), 0);
    const limit = [5, 10, 20, 45, 90, 180].find(n => n >= peak * 1.05) ?? 180;
    const toY = angle => top + (limit - angle) * (bottom - top) / (2 * limit);
    ctx.fillStyle = "#10222a";
    ctx.fillRect(0, 0, w, h);
    ctx.font = "13px sans-serif";
    ctx.textBaseline = "middle";
    ctx.fillStyle = "#b4ccd2";
    ctx.strokeStyle = "#35515d";
    for (const angle of [-limit, -limit / 2, 0, limit / 2, limit]) {
      const y = toY(angle);
      ctx.textAlign = "right";
      ctx.fillText(angle + "°", left - 6, y);
      ctx.beginPath();
      ctx.moveTo(left, y);
      ctx.lineTo(right, y);
      ctx.stroke();
    }
    for (let seconds = -30; seconds <= 0; seconds += 5) {
      const x = right + seconds * (right - left) / 30;
      ctx.textAlign = "center";
      ctx.fillText(seconds === 0 ? "0 s" : String(seconds), x, bottom + 15);
      ctx.beginPath();
      ctx.moveTo(x, top);
      ctx.lineTo(x, bottom);
      ctx.stroke();
    }
    if (!points.length) return;
    for (const [key, color] of axes) {
      ctx.strokeStyle = color;
      ctx.lineWidth = 2;
      ctx.beginPath();
      let previous;
      for (const point of points) {
        const x = right - (last - point.tick) * (right - left) / windowUs;
        if (x < left) continue;
        const angle = point[key], y = toY(angle);
        if (!previous || point.tick - previous.tick > maxGapUs || Math.abs(previous[key] - angle) > 180) {
          ctx.moveTo(x, y);
        } else {
          ctx.lineTo(x, y);
        }
        previous = point;
      }
      ctx.stroke();
    }
    ctx.lineWidth = 1;
  }

  return {
    clear() {
      points.length = 0;
      last = undefined;
      this.unavailable();
    },
    unavailable() {
      for (const [key] of axes) values[key].textContent = "—";
      draw();
    },
    push(tick, pose) {
      if (last === tick) return;
      if (last > tick) points.length = 0;
      const yaw = pose.yaw >= 180 ? pose.yaw - 360 : pose.yaw;
      last = tick;
      points.push({ tick, roll: pose.roll, pitch: pose.pitch, yaw });
      while (points.length && tick - points[0].tick > windowUs) points.shift();
      for (const [key] of axes) values[key].textContent = points.at(-1)[key].toFixed(1) + "°";
      draw();
    },
  };
}
