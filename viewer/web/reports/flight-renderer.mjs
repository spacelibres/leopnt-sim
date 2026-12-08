import { canvasFlightPainter } from "./flight-canvas-painter.mjs";
import { movingPss } from "./light-time.mjs";
import { firstFourOrder } from "./sequential-reception.mjs";
import { validPositionSigma } from "./pose-reception.mjs";
import { cross, dot, unit, flightTrailKnots } from "./flight-model.mjs";

const I = [
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
];
const WHITE = [0.82, 0.88, 0.89],
  BLACK = [0.16, 0.22, 0.25],
  TEAL = [0.1, 0.86, 0.75];
const ORANGE = [1, 0.57, 0.2],
  PINK = [0.98, 0.48, 0.78],
  MEASURED = [1, 0.27, 0.27];
const add = (a, b) => a.map((v, i) => v + b[i]);
const sub = (a, b) => a.map((v, i) => v - b[i]);
const scale = (v, s) => v.map((x) => x * s);
const TAU = 2 * Math.PI;

class Shape {
  vertices = [];
  line(a, b, color) {
    for (const v of [a, b]) this.vertices.push(...v, ...color, 0, 0, 0);
  }
  triangle(a, b, c, color) {
    const n = cross(sub(b, a), sub(c, a)),
      length = Math.hypot(...n);
    if (length === 0) return;
    for (const v of [a, b, c])
      this.vertices.push(...v, ...color, ...scale(n, 1 / length));
  }
  tube(a, b, r, color, sides = 10) {
    const axis = unit(sub(b, a)),
      u = unit(cross(axis, Math.abs(axis[2]) < 0.85 ? I[2] : I[1]));
    const v = cross(axis, u);
    const rim = (i) =>
      add(
        scale(u, r * Math.cos((TAU * i) / sides)),
        scale(v, r * Math.sin((TAU * i) / sides)),
      );
    for (let i = 0; i < sides; i++) {
      const p = rim(i),
        q = rim(i + 1),
        ap = add(a, p),
        aq = add(a, q),
        bp = add(b, p),
        bq = add(b, q);
      this.triangle(ap, aq, bq, color);
      this.triangle(ap, bq, bp, color);
      this.triangle(a, aq, ap, color);
      this.triangle(b, bp, bq, color);
    }
  }
  box(c, d, color) {
    const p = Array.from({ length: 8 }, (_, i) =>
      c.map((v, j) => v + (((i >> j) & 1 ? 1 : -1) * d[j]) / 2),
    );
    for (const [a, b, k, l] of [
      [0, 2, 3, 1],
      [4, 5, 7, 6],
      [0, 1, 5, 4],
      [2, 6, 7, 3],
      [0, 4, 6, 2],
      [1, 3, 7, 5],
    ]) {
      this.triangle(p[a], p[b], p[k], color);
      this.triangle(p[a], p[k], p[l], color);
    }
  }
}

function airframe() {
  const m = new Shape();
  // Coordinates are drawing units in the forward/right/down body frame.
  const stations = [
    [-0.54, 0.17, 0.09],
    [-0.32, 0.31, 0.18],
    [0.28, 0.29, 0.16],
    [0.56, 0.16, 0.09],
  ];
  const ring = ([x, w, h]) => [
    [x, -w * 0.65, -h],
    [x, w * 0.65, -h],
    [x, w, -h * 0.5],
    [x, w, h * 0.5],
    [x, w * 0.6, h],
    [x, -w * 0.6, h],
    [x, -w, h * 0.5],
    [x, -w, -h * 0.5],
  ];
  for (let i = 0; i < stations.length - 1; i++) {
    const a = ring(stations[i]),
      b = ring(stations[i + 1]);
    for (let j = 0; j < a.length; j++) {
      const k = (j + 1) % a.length,
        col = j === 0 ? WHITE : j === 4 ? BLACK : [0.42, 0.52, 0.57];
      m.triangle(a[j], b[j], b[k], col);
      m.triangle(a[j], b[k], a[k], col);
    }
  }
  for (const [st, col] of [
    [stations[0], BLACK],
    [stations.at(-1), TEAL],
  ]) {
    const loop = ring(st);
    for (let i = 0; i < 8; i++)
      m.triangle([st[0], 0, 0], loop[i], loop[(i + 1) % 8], col);
  }
  m.box([0.08, 0, -0.205], [0.27, 0.25, 0.07], ORANGE);
  for (const side of [-1, 1]) {
    for (const end of [-1, 1]) {
      const x = end * 0.68,
        y = side * 0.73;
      m.tube([end * 0.18, side * 0.17, 0.015], [x, y, 0.02], 0.073, WHITE);
      m.tube([x, y, 0.1], [x, y, -0.15], 0.109, BLACK);
      m.tube([x, y, -0.13], [x, y, -0.17], 0.097, end > 0 ? TEAL : ORANGE);
      m.tube(
        [end * 0.26, side * 0.2, 0.04],
        [end * 0.33, side * 0.33, 0.38],
        0.029,
        BLACK,
      );
    }
    m.tube([-0.45, side * 0.33, 0.38], [0.48, side * 0.33, 0.38], 0.032, WHITE);
  }
  return m;
}
function propeller() {
  const m = new Shape();
  for (const s of [-1, 1]) {
    const a = [s * 0.04, -s * 0.032, 0],
      b = [s * 0.13, s * 0.078, -0.017],
      c = [s * 0.47, s * 0.095, 0],
      d = [s * 0.48, s * 0.035, 0.018];
    m.triangle(a, b, c, [0.66, 0.84, 0.84]);
    m.triangle(a, c, d, [0.5, 0.68, 0.7]);
    m.triangle(c, d, [s * 0.53, s * 0.077, 0], TEAL);
  }
  return m;
}

function packetLink(epoch, observation, object) {
  const packet =
    observation ??
    (object && epoch.packets?.find((p) => p.display_object === object));
  if (epoch?.capture?.traces?.has(packet?.traceId))
    return {
      traceId: packet.traceId,
      dataset: epoch.capture.dataset_sha512,
      metadata: epoch.capture.metadata_sha256,
      fleet: packet.fleet_number,
    };
}
function atFirstOverlap(epoch, name) {
  const sources = epoch.firstPeak?.sources;
  return sources?.length >= 2 && sources.includes(name);
}
function modeledPassWithoutCapture(epoch, name) {
  return (
    !epoch.capture?.observations &&
    epoch.nominalReception?.channels.get(name)?.threshold === true
  );
}
function receptionLabel(epoch, name, received) {
  const overlap = atFirstOverlap(epoch, name) ? " · 首个重叠峰" : "";
  if (received) {
    const recovered = epoch.packets?.some(p =>
      p.display_object === name && p.interference_cancellation);
    return (recovered ? " · 干扰抵消后解码" : " · 收") + overlap;
  }
  if (epoch.modelEmitters && !epoch.modelEmitters.has(name)) return " · 仅 OCM";
  if (epoch.enabledEmitters && !epoch.enabledEmitters.has(name))
    return " · 已关闭";
  if (epoch.decodedObjects?.has(name)) return " · 已解码未测距" + overlap;
  if (epoch.parityAtSourceTick?.has(name)) return " · 同样点匿名峰校验失败" + overlap;
  if (modeledPassWithoutCapture(epoch, name))
    return " · 模型过门限 · 无 IQ 观测";
  if (epoch.code5Mode && !epoch.capture?.observations) return " · 无观测";
  return (epoch.code5Mode ? " · 本窗无配对报文" : " · 未收") + overlap;
}

function webglFlightPainter(canvas, gl, invalidate) {
  const shader = (type, source) => {
    const s = gl.createShader(type);
    gl.shaderSource(s, source);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS))
      throw Error(gl.getShaderInfoLog(s));
    return s;
  };
  const program = gl.createProgram();
  gl.attachShader(
    program,
    shader(
      gl.VERTEX_SHADER,
      `
    attribute vec3 pos, col, norm;
    uniform vec3 eye, cameraRight, cameraUp, sight, origin, stretch;
    uniform mat3 basis;
    uniform vec2 perspective; uniform float pointSize; uniform bool textured; varying vec2 mapUV;
    varying vec3 tint;
    void main(){
      gl_PointSize=pointSize;
      vec3 rel=origin + basis*(pos*stretch)-eye;
      float z=dot(sight,rel);
      gl_Position=vec4(dot(cameraRight,rel)*perspective.x,dot(cameraUp,rel)*perspective.y,
                       1.00002*z-0.06,z);
      float light=dot(norm,norm)<0.1?1.0:0.63+0.37*abs(dot(basis*norm,vec3(0.3,-0.4,0.866)));
      tint=col*light; mapUV=col.xy;
    }`,
    ),
  );
  gl.attachShader(
    program,
    shader(
      gl.FRAGMENT_SHADER,
      `
    precision mediump float; varying vec3 tint; varying vec2 mapUV;
    uniform bool textured, orbitPoints, flexureRing; uniform sampler2D basemap;
    void main(){
      if(orbitPoints){
        float r=distance(gl_PointCoord,vec2(.5));
        if(r>.5 || (flexureRing && r<.32)) discard;
        gl_FragColor=vec4(mix(tint,tint*.23,smoothstep(.3,.5,r)),1.);
      }else gl_FragColor=textured?vec4(texture2D(basemap,mapUV).rgb*vec3(.72,.80,.82),1.):vec4(tint,1.);
    }`,
    ),
  );
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS))
    throw Error(gl.getProgramInfoLog(program));
  gl.useProgram(program);
  const attr = ["pos", "col", "norm"].map((k) =>
    gl.getAttribLocation(program, k),
  );
  attr.forEach((i) => gl.enableVertexAttribArray(i));
  const u = Object.fromEntries(
    [
      "eye",
      "cameraRight",
      "cameraUp",
      "sight",
      "origin",
      "stretch",
      "basis",
      "perspective",
      "orbitPoints",
      "flexureRing",
      "pointSize",
    ].map((k) => [k, gl.getUniformLocation(program, k)]),
  );
  gl.enable(gl.DEPTH_TEST);
  gl.clearColor(0, 0, 0, 0);
  let tileReady = false;
  const textured = gl.getUniformLocation(program, "textured"),
    texture = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texImage2D(
    gl.TEXTURE_2D,
    0,
    gl.RGBA,
    1,
    1,
    0,
    gl.RGBA,
    gl.UNSIGNED_BYTE,
    new Uint8Array([0, 0, 0, 255]),
  );
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  // The same display-only OpenStreetMap raster source as the archive globe.
  const tile = new Image();
  tile.crossOrigin = "anonymous";
  tile.onload = () => {
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, tile);
    tileReady = true;
    canvas.dataset.basemap = "ready";
    invalidate();
  };
  tile.onerror = () => {
    canvas.dataset.basemap = "unavailable";
  };
  tile.src = "https://tile.openstreetmap.org/0/0/0.png";
  const modes = { lines: gl.LINES, triangles: gl.TRIANGLES, points: gl.POINTS };
  return {
    get tileReady() { return tileReady; },
    mesh(vertices, mode, dynamic = false) {
      const buffer = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, vertices, dynamic ? gl.DYNAMIC_DRAW : gl.STATIC_DRAW);
      return { buffer, mode: modes[mode], count: vertices.length / 9 };
    },
    update(mesh, vertices) {
      gl.bindBuffer(gl.ARRAY_BUFFER, mesh.buffer);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, vertices);
    },
    release(mesh) { gl.deleteBuffer(mesh.buffer); },
    begin(left, bottom, width, height, inset) {
      if (inset) {
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(left, bottom, width, height);
        gl.clearColor(0.045, 0.105, 0.13, 1);
      } else {
        gl.disable(gl.SCISSOR_TEST);
        gl.clearColor(0, 0, 0, 0);
      }
      gl.viewport(left, bottom, width, height);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    },
    resetViewport() {
      gl.disable(gl.SCISSOR_TEST);
      gl.clearColor(0, 0, 0, 0);
      gl.viewport(0, 0, canvas.width, canvas.height);
    },
    camera(eye, right, up, front, width, height) {
      gl.uniform3fv(u.eye, eye);
      gl.uniform3fv(u.cameraRight, right);
      gl.uniform3fv(u.cameraUp, up);
      gl.uniform3fv(u.sight, front);
      gl.uniform2f(u.perspective, (2.1 * height) / width, 2.1);
    },
    draw(mesh, origin, basis, stretch, count, style) {
      if (style.depthOffset) {
        gl.enable(gl.POLYGON_OFFSET_FILL);
        gl.polygonOffset(1, 1);
      }
      if (style.textured) gl.uniform1i(textured, 1);
      if (style.pointSize) {
        gl.uniform1i(u.orbitPoints, 1);
        gl.uniform1i(u.flexureRing, style.ring ? 1 : 0);
        gl.uniform1f(u.pointSize, style.pointSize * Math.min(devicePixelRatio, 2));
      }
      gl.uniform3fv(u.origin, origin);
      gl.uniform3fv(u.stretch, stretch);
      gl.uniformMatrix3fv(u.basis, false, basis.flat());
      gl.bindBuffer(gl.ARRAY_BUFFER, mesh.buffer);
      attr.forEach((loc, i) =>
        gl.vertexAttribPointer(loc, 3, gl.FLOAT, false, 36, i * 12),
      );
      gl.drawArrays(mesh.mode, 0, count);
      if (style.pointSize) {
        gl.uniform1i(u.orbitPoints, 0);
        gl.uniform1i(u.flexureRing, 0);
      }
      if (style.textured) gl.uniform1i(textured, 0);
      if (style.depthOffset) gl.disable(gl.POLYGON_OFFSET_FILL);
    },
  };
}

export function attitudeViewport(canvas) {
  const painter = canvasFlightPainter(canvas);
  const body = painter.mesh(new Float32Array(airframe().vertices), "triangles");
  const axes = new Shape();
  axes.line([0, 0, 0], [1.9, 0, 0], [0.36, 0.85, 0.99]);
  axes.line([0, 0, 0], [0, 1.9, 0], [1, 0.63, 0.32]);
  axes.line([0, 0, 0], [0, 0, 1.7], [0.66, 0.93, 0.59]);
  const axisMesh = painter.mesh(new Float32Array(axes.vertices), "lines");
  const mast = new Shape();
  mast.line([0, 0, -0.2], [0, 0, -0.95], WHITE);
  const mastMesh = painter.mesh(new Float32Array(mast.vertices), "lines");
  let yaw = -0.85, pitch = 0.45, distance = 4.5, last, basis;
  function render(next = basis) {
    basis = next;
    if (!canvas.clientWidth || !canvas.clientHeight) return;
    const ratio = Math.min(devicePixelRatio || 1, 2);
    const width = Math.round(canvas.clientWidth * ratio), height = Math.round(canvas.clientHeight * ratio);
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    painter.begin(0, 0, width, height, false);
    if (!basis) return;
    const origin = [0, 0, 0], stretch = [1, 1, 1];
    const eye = [Math.cos(yaw) * Math.cos(pitch), Math.sin(yaw) * Math.cos(pitch), Math.sin(pitch)].map(v => v * distance);
    const front = unit(scale(eye, -1)), right = unit(cross(front, [0, 0, 1]));
    painter.camera(eye, right, cross(right, front), front, width, height);
    painter.draw(body, origin, basis, stretch, body.count, {});
    painter.draw(mastMesh, origin, basis, stretch, mastMesh.count, {});
    painter.draw(axisMesh, origin, basis, stretch, axisMesh.count, {});
  }
  function rotate(dx, dy) {
    yaw += dx * 0.01;
    pitch = Math.min(1.42, Math.max(-1.42, pitch + dy * 0.01));
    render();
  }
  canvas.onpointerdown = event => {
    if (event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    last = [event.clientX, event.clientY];
  };
  canvas.onpointermove = event => {
    if (!last) return;
    rotate(event.clientX - last[0], event.clientY - last[1]);
    last = [event.clientX, event.clientY];
  };
  canvas.onlostpointercapture = () => { last = null; };
  canvas.addEventListener("wheel", event => {
    event.preventDefault();
    distance = Math.min(7, Math.max(2.7, distance * Math.exp(event.deltaY * 0.002)));
    render();
  }, { passive: false });
  canvas.onkeydown = event => {
    const step = { ArrowLeft: [-14, 0], ArrowRight: [14, 0], ArrowUp: [0, -14], ArrowDown: [0, 14] }[event.key];
    if (!step) return;
    event.preventDefault();
    rotate(...step);
  };
  new ResizeObserver(() => render()).observe(canvas);
  return render;
}

export function renderer(canvas, invalidate = () => {}, software = false) {
  const gl = software ? null : canvas.getContext("webgl", { alpha: true, antialias: true });
  const painter = gl ? webglFlightPainter(canvas, gl, invalidate) : canvasFlightPainter(canvas);
  canvas.dataset.renderer = painter.software ? "software" : "webgl";
  const mesh = (shape, mode) => painter.mesh(new Float32Array(shape.vertices), mode);
  let skyVertices, skyMesh, markerVertices, markerMesh, displayedOrbit, orbitMesh;
  function drawConstellation(layer, inset, orbit) {
    const occluded = painter.software ? earthOcclusion(globeRay.eye) : undefined;
    const pointStyle = { pointSize: inset ? 1.5 : 3.5, hiddenPoint: occluded };
    if (orbit?.names.length) {
      if (displayedOrbit !== orbit) {
        if (orbitMesh?.count === orbit.names.length) painter.update(orbitMesh, orbit.vertices);
        else {
          if (orbitMesh) painter.release(orbitMesh);
          orbitMesh = painter.mesh(orbit.vertices, "points", true);
        }
        displayedOrbit = orbit;
      }
      drawStyled(orbitMesh, pointStyle);
    } else if (layer?.count) {
      const vertices = layer.poseThresholdBounds?.status === "available"
        ? layer.vertices : (layer.arrivals?.vertices ?? layer.vertices);
      if (vertices !== skyVertices) {
        if (skyMesh) painter.release(skyMesh);
        skyVertices = vertices;
        skyMesh = mesh({vertices}, "points");
      }
      drawStyled(skyMesh, pointStyle);
    }
    if (!layer?.count) return;
    const markers = layer.arrivals?.flexureMarkers;
    if (markers !== markerVertices) {
      if (markerMesh) painter.release(markerMesh);
      markerVertices = markers;
      markerMesh = markers?.length ? mesh({vertices: markers}, "points") : null;
    }
    if (markerMesh)
      drawStyled(markerMesh, { pointSize: inset ? 5 : 11, ring: true, hiddenPoint: occluded });
  }
  function earthOcclusion(eye) {
    const observer = normalizedEarth(eye);
    return point => {
      const delta = sub(normalizedEarth(point), observer);
      const t = Math.max(0, Math.min(1, -dot(observer, delta) / dot(delta, delta)));
      const nearest = add(observer, scale(delta, t));
      return dot(nearest, nearest) < 1 - 1e-7;
    };
  }
  const lineMesh = (s) => mesh(s, "lines");
  const body = mesh(airframe(), "triangles"),
    rotor = mesh(propeller(), "triangles");
  const loops = new Shape(),
    projectedAxes = new Shape(),
    antennaLoops = new Shape(),
    rangeLoops = new Shape(),
    fixLoops = new Shape();
  const rangeColor = [0.78, 0.68, 1];
  for (const [a, b] of [
    [0, 1],
    [1, 2],
    [2, 0],
  ]) {
    const point = (theta) =>
      I[0].map((_, k) =>
        k === a ? Math.cos(theta) : k === b ? Math.sin(theta) : 0,
      );
    for (let j = 0; j < 80; j++) {
      const p = point((j * TAU) / 80),
        q = point(((j + 1) * TAU) / 80);
      loops.line(p, q, PINK);
      antennaLoops.line(p, q, TEAL);
      rangeLoops.line(p, q, rangeColor);
      if (a === 0 && b === 1) projectedAxes.line(p, q, TEAL);
      fixLoops.line(p, q, [1, 0.77, 0.28]);
    }
  }
  projectedAxes.line([0, 0, -1], [0, 0, 1], [1, 0.77, 0.28]);
  const projectionMark = lineMesh(projectedAxes),
    ellipse = lineMesh(loops),
    antennaEllipse = lineMesh(antennaLoops),
    rangeEllipse = lineMesh(rangeLoops),
    fixEllipse = lineMesh(fixLoops);
  const mark = new Shape(),
    ray = new Shape();
  for (const axis of I) mark.line(scale(axis, -1), axis, [1, 0.82, 0.4]);
  for (let j = 0; j < 32; j++)
    mark.line(
      [Math.cos((j * TAU) / 32), Math.sin((j * TAU) / 32), 0],
      [Math.cos(((j + 1) * TAU) / 32), Math.sin(((j + 1) * TAU) / 32), 0],
      [1, 0.82, 0.4],
    );
  ray.line([0, 0, 0], [0, 0, 1], [0.48, 0.7, 1]);
  const fixMark = lineMesh(mark),
    sightRay = lineMesh(ray);
  let earth,
    mapSurface,
    graticule,
    normalizedEarth,
    earthCentre;
  let geoidSurface, geoidLines, geoPoint, earthFrameTransform, globeRay, aircraftHit;
  function geoidGeometry(nodes) {
    if (!geoPoint || !nodes) return;
    const shape = new Shape(),
      lines = new Shape();
    function vertex(y, x) {
      const n = nodes[y * 180 + (x % 180)],
        lat = 90 - y * 2,
        lon = x * 2 - 180;
      const v = geoPoint(lat, lon, n);
      const colors = [
        [0.13, 0.22, 0.63],
        [0.13, 0.62, 0.8],
        [0.35, 0.72, 0.66],
        [0.97, 0.78, 0.46],
        [0.88, 0.32, 0.22],
      ];
      const ramp = Math.min(4, Math.max(0, (n + 110) / 55)),
        k = Math.min(3, Math.floor(ramp));
      const color = colors[k].map(
        (a, i) => a + (ramp - k) * (colors[k + 1][i] - a),
      );
      return { v, color };
    }
    const rows = Array.from({ length: 91 }, (_, y) =>
      Array.from({ length: 181 }, (_, x) => vertex(y, x)),
    );
    const stride = painter.software ? 3 : 1;
    for (let y = 0; y < 90; y += stride)
      for (let x = 0; x < 180; x += stride) {
        const a = rows[y][x],
          b = rows[y][x + stride],
          c = rows[y + stride][x + stride],
          d = rows[y + stride][x];
        for (const p of [a, b, c, a, c, d])
          shape.vertices.push(...p.v, ...p.color, 0, 0, 0);
        if (y % 10 === 0) lines.line(a.v, b.v, [0.17, 0.38, 0.42]);
        if (x % 10 === 0) lines.line(a.v, d.v, [0.17, 0.38, 0.42]);
      }
    if (geoidSurface) {
      painter.release(geoidSurface);
      painter.release(geoidLines);
    }
    geoidSurface = mesh(shape, "triangles");
    geoidLines = lineMesh(lines);
  }
  function globePoint(x, y) {
    if (!globeRay || !earthFrameTransform) return null;
    const { eye, front, right, up, width, height } = globeRay;
    const world = add(
      front,
      add(
        scale(right, (x - width / 2) / (1.05 * height)),
        scale(up, (height / 2 - y) / (1.05 * height)),
      ),
    );
    const q = normalizedEarth(eye),
      d = sub(normalizedEarth(add(eye, world)), q);
    const a = dot(d, d),
      b = dot(q, d),
      c = dot(q, q) - 1,
      disc = b * b - a * c;
    if (disc < 0) return null;
    const t = (-b - Math.sqrt(disc)) / a;
    return t > 0
      ? earthFrameTransform.toECEF(scale(add(eye, scale(world, t)), 1e6))
      : null;
  }
  function satelliteAt(x, y) {
    if (!globeRay?.layer) return null;
    const { layer, orbit, eye, front, right, up, width, height } = globeRay;
    const vertices = orbit?.vertices ?? layer.vertices;
    const origin = normalizedEarth(eye);
    let best = null,
      radius = 4,
      nearest = Infinity;
    for (let i = 0; i < vertices.length / 9; i++) {
      const p = vertices.subarray(9 * i, 9 * i + 3);
      const v = sub(p, eye),
        z = dot(v, front);
      if (z <= 0) continue;
      let distance = Math.hypot(
        width / 2 + (1.05 * height * dot(v, right)) / z - x,
        height / 2 - (1.05 * height * dot(v, up)) / z - y,
      );
      if (!orbit && layer.navigationRows?.includes(i)) {
        const rimDistance = Math.abs(
          distance - (1.05 * height * globeRay.navigationRimRadius) / z,
        );
        if (rimDistance <= 1.5) distance = Math.min(distance, rimDistance);
      }
      if (!orbit && layer.arrivals?.changedRows?.has(i)) {
        const rimDistance = Math.abs(distance - globeRay.flexureRimRadius);
        if (rimDistance <= 1.5) distance = Math.min(distance, rimDistance);
      }
      if (distance > radius || (distance === radius && z >= nearest)) continue;
      const ray = sub(normalizedEarth(p), origin);
      const u = Math.min(1, Math.max(0, -dot(origin, ray) / dot(ray, ray)));
      if (Math.hypot(...add(origin, scale(ray, u))) < 1 - 1e-7) continue;
      best = i;
      radius = distance;
      nearest = z;
    }
    if (best === null) return null;
    const row = orbit ? layer.rowOf(orbit.names[best]) : best;
    return row < 0 ? null : {
      ...layer.record(row), sight: layer.sightAt(row), arrival: layer.arrivals?.at(row), layer,
      orbitTime: orbit?.time,
    };
  }
  function drawEarth(showGeoid) {
    if (showGeoid && geoidSurface) {
      drawStyled(geoidSurface, { depthOffset: true });
    } else if (painter.tileReady) {
      drawStyled(mapSurface, { depthOffset: true, textured: true });
    } else drawStyled(earth, { depthOffset: true });
    const grid = showGeoid && geoidSurface ? geoidLines : graticule;
    if (painter.software) {
      const observer = normalizedEarth(globeRay.eye);
      const hiddenPoint = point => {
        const surface = normalizedEarth(point);
        return dot(surface, sub(observer, surface)) <= 0;
      };
      drawStyled(grid, { hiddenPoint });
    } else draw(grid);
  }
  function earthFrame(toENU) {
    earthFrameTransform = toENU;
    const surface = new Shape(),
      mapped = new Shape(),
      grid = new Shape();
    const a = 6378137,
      e2 = 1 - (1 - 1 / 298.257223563) ** 2;
    const centre = scale(toENU([0, 0, 0]), 1e-6);
    earthCentre = centre;
    const axes = I.map((axis) =>
      sub(scale(toENU(scale(axis, 1e6)), 1e-6), centre),
    );
    normalizedEarth = (p) =>
      axes.map(
        (axis, i) =>
          dot(sub(p, centre), axis) /
          (a * 1e-6 * (i === 2 ? Math.sqrt(1 - e2) : 1)),
      );
    function point(lat, lon, h = 0) {
      const phi = (lat * Math.PI) / 180,
        lam = (lon * Math.PI) / 180;
      const n = a / Math.sqrt(1 - e2 * Math.sin(phi) ** 2);
      return scale(
        toENU([
          (n + h) * Math.cos(phi) * Math.cos(lam),
          (n + h) * Math.cos(phi) * Math.sin(lam),
          (n * (1 - e2) + h) * Math.sin(phi),
        ]),
        1e-6,
      );
    }
    geoPoint = point;
    const step = painter.software ? 5 : 3;
    for (let lat = -90; lat < 90; lat += step)
      for (let lon = -180; lon < 180; lon += step) {
        const p = point(lat, lon),
          q = point(lat, lon + step),
          r = point(lat + step, lon + step),
          s = point(lat + step, lon);
        const uv = (lat, lon) => [
          (lon + 180) / 360,
          Math.min(
            1,
            Math.max(
              0,
              (1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) / 2,
            ),
          ),
        ];
        if (!painter.software) for (const [v, la, lo] of [
          [p, lat, lon],
          [q, lat, lon + step],
          [r, lat + step, lon + step],
          [p, lat, lon],
          [r, lat + step, lon + step],
          [s, lat + step, lon],
        ])
          mapped.vertices.push(...v, ...uv(la, lo), 0, 0, 0, 0);
        surface.triangle(p, q, r, [0.1, 0.24, 0.29]);
        surface.triangle(p, r, s, [0.1, 0.24, 0.29]);
        if (lat % 15 === 0) grid.line(p, q, [0.21, 0.44, 0.49]);
        if (lon % 15 === 0) grid.line(p, s, [0.21, 0.44, 0.49]);
      }
    earth = mesh(surface, "triangles");
    if (!painter.software) mapSurface = mesh(mapped, "triangles");
    graticule = lineMesh(grid);
  }
  const rings = new Shape();
  for (let j = 0; j < 70; j++)
    rings.line(
      [0.53 * Math.cos((TAU * j) / 70), 0.53 * Math.sin((TAU * j) / 70), 0],
      [
        0.53 * Math.cos((TAU * (j + 1)) / 70),
        0.53 * Math.sin((TAU * (j + 1)) / 70),
        0,
      ],
      [0.19, 0.36, 0.38],
    );
  const disk = lineMesh(rings);
  // A local metric reference plane at launch height. Short grid segments
  // stay in the view frustum as the camera moves close to the airframe.
  const floor = new Shape(),
    floorGrid = new Shape(),
    extentM = 240;
  const floorColor = [0.095, 0.17, 0.19];
  for (let x = -extentM; x < extentM; x += 20)
    for (let y = -extentM; y < extentM; y += 20) {
      const quad = [
        [x, y, 0],
        [x + 20, y, 0],
        [x + 20, y + 20, 0],
        [x, y + 20, 0],
      ];
      floor.triangle(quad[0], quad[1], quad[2], floorColor);
      floor.triangle(quad[0], quad[2], quad[3], floorColor);
      floorGrid.line(quad[0], quad[1], [0.24, 0.39, 0.4]);
      floorGrid.line(quad[0], quad[3], [0.24, 0.39, 0.4]);
      for (const offset of [5, 10, 15]) {
        floorGrid.line(
          [x + offset, y, 0],
          [x + offset, y + 20, 0],
          [0.15, 0.26, 0.28],
        );
        floorGrid.line(
          [x, y + offset, 0],
          [x + 20, y + offset, 0],
          [0.15, 0.26, 0.28],
        );
      }
    }
  const floorMesh = mesh(floor, "triangles"),
    floorLines = lineMesh(floorGrid);
  const routeSteps = 420;
  let grid, path, navigationPath;
  let routePoints = [];
  const navTrailColor = [1, 0.77, 0.28];
  function route(m, fromLaunch = false) {
    for (const b of [grid, path, navigationPath])
      if (b) painter.release(b);
    const g = new Shape(),
      extent = Math.ceil(Math.max(50, m.radius * 4, m.height * 2) / 5) * 5;
    for (let i = -extent; i <= extent; i += 2) {
      const c = i % 10 === 0 ? [0.16, 0.28, 0.32] : [0.1, 0.19, 0.23];
      g.line([-extent, i, 0], [extent, i, 0], c);
      g.line([i, -extent, 0], [i, extent, 0], c);
    }
    const pad = [0.36, 0.65, 0.65];
    for (let j = 0; j < 72; j++)
      g.line(
        [
          1.45 * Math.cos((j * TAU) / 72),
          1.45 * Math.sin((j * TAU) / 72),
          0.012,
        ],
        [
          1.45 * Math.cos(((j + 1) * TAU) / 72),
          1.45 * Math.sin(((j + 1) * TAU) / 72),
          0.012,
        ],
        pad,
      );
    g.line([-0.35, -0.5, 0.013], [-0.35, 0.5, 0.013], pad);
    g.line([0.35, -0.5, 0.013], [0.35, 0.5, 0.013], pad);
    g.line([-0.35, 0, 0.013], [0.35, 0, 0.013], pad);
    grid = lineMesh(g);
    const trail = new Shape(),
      navTrail = new Shape();
    routePoints = flightTrailKnots(m, routeSteps, fromLaunch);
    for (let j = 1; j < routePoints.length; j++) {
      const a = routePoints[j - 1],
        b = routePoints[j];
      trail.line(a.position, b.position, TEAL);
      if (a.navigation && b.navigationBefore)
        navTrail.line(a.navigation, b.navigationBefore, navTrailColor);
    }
    path = lineMesh(trail);
    navigationPath = lineMesh(navTrail);
  }
  const plain = {};
  const draw = (
    buffer,
    origin = [0, 0, 0],
    basis = I,
    stretch = [1, 1, 1],
    count = buffer.count,
    style = plain,
  ) => painter.draw(buffer, origin, basis, stretch, count, style);
  const drawStyled = (buffer, style, origin) =>
    draw(buffer, origin, undefined, undefined, undefined, style);
  const unitLine = (color) => {
    const shape = new Shape();
    shape.line([0, 0, 0], [0, 0, 1], color);
    return lineMesh(shape);
  };
  const trailHead = unitLine(TEAL),
    measuredHead = unitLine(MEASURED),
    navigationHead = unitLine(navTrailColor),
    supportLine = unitLine([1, 0.73, 0.29]),
    rangeDifferenceLine = unitLine([0.98, 0.55, 0.82]),
    missedLine = unitLine([0.44, 0.48, 0.51]);
  const approachingLine = unitLine([0.24, 0.94, 0.87]),
    recedingLine = unitLine([0.83, 0.61, 1]);
  const dashedRay = new Shape();
  for (let i = 0; i < 10; i++)
    dashedRay.line([0, 0, i / 10], [0, 0, (i + 0.6) / 10], [0.9, 0.79, 0.55]);
  const modelOnlyRay = lineMesh(dashedRay);
  let passiveTrail, passiveSegments = [];
  function drawPositionEstimate(estimate, antenna, size) {
    draw(fixMark, estimate, I, Array(3).fill(size));
    draw(rangeDifferenceLine, antenna, [I[0], I[1], sub(estimate, antenna)]);
  }
  function drawPassiveScene(passive, metresToScene, size, label, rayLength = null, drawLinks = true) {
    if (!passive) return;
    const segments = passive.segments;
    if (segments.length !== passiveSegments.length ||
        segments.some(([start, end], index) =>
          start !== passiveSegments[index][0] || end !== passiveSegments[index][1])) {
      const trail = new Shape();
      for (const [start, end] of segments) trail.line(start, end, [1, 0.73, 0.29]);
      if (passiveTrail) painter.release(passiveTrail);
      passiveTrail = segments.length ? lineMesh(trail) : null;
      passiveSegments = segments;
    }
    if (passiveTrail) draw(passiveTrail, undefined, I, Array(3).fill(metresToScene));
    const fix = passive.fix;
    if (!fix) return;
    const position = scale(fix.position, metresToScene), truth = scale(fix.truth, metresToScene);
    drawPositionEstimate(position, truth, size);
    label?.("Ku IQ 定位 · " + fix.time.toFixed(3) + " s", position);
    if (!drawLinks) return;
    for (const link of fix.links) {
      const origin = scale(link.antenna, metresToScene);
      const delta = sub(link.satellite, link.antenna);
      const span = rayLength == null ? scale(delta, metresToScene) : scale(unit(delta), rayLength);
      const end = add(origin, span);
      draw(sightRay, origin, [I[0], I[1], span]);
      if (rayLength == null) draw(fixMark, end, I, Array(3).fill(size * 0.65));
      label?.("仿真通道 " + link.fleet + " · 参与", end);
    }
  }
  function drawFlightTrails(state, metresToScene = 1, showNavigation = true) {
    if (!path) return;
    const index = routePoints.findLastIndex((k) => k.t <= state.t);
    const start = routePoints[index];
    if (!start) return;
    const stretch = Array(3).fill(metresToScene);
    draw(path, undefined, I, stretch, index * 2);
    if (showNavigation && start.navSegments)
      draw(navigationPath, undefined, I, stretch, start.navSegments * 2);
    if (state.t > start.t) {
      const partial = (line, a, b) =>
        draw(line, scale(a, metresToScene), [
          I[0],
          I[1],
          scale(sub(b, a), metresToScene),
        ]);
      partial(trailHead, start.position, state.position);
      if (showNavigation && start.navigation && state.navPosition)
        partial(navigationHead, start.navigation, state.navPosition);
    }
  }
  // Overlay the measured ground track beside the simulated flight trail.  The
  // polyline is rebuilt only when its shape or local origin changes.
  let measuredTrail, measuredSignature = "";
  function drawMeasuredTrack(track, size, label) {
    if (!track?.segments?.length) {
      if (measuredTrail) {
        painter.release(measuredTrail);
        measuredTrail = undefined;
        measuredSignature = "";
      }
      return;
    }
    const signature =
      track.segments.map((s) => s.length).join(",") + "|" + track.origin_ecef.join(",");
    if (signature !== measuredSignature) {
      const shape = new Shape();
      for (const segment of track.segments)
        for (let j = 1; j < segment.length; j++)
          shape.line(segment[j - 1], segment[j], MEASURED);
      if (measuredTrail) painter.release(measuredTrail);
      measuredTrail = shape.vertices.length ? lineMesh(shape) : undefined;
      measuredSignature = signature;
    }
    if (measuredTrail) draw(measuredTrail);
    const newest = track.segments.at(-1).at(-1);
    if (track.head && Math.hypot(...sub(track.head, newest)) > 0.01)
      draw(measuredHead, newest, [I[0], I[1], sub(track.head, newest)]);
    for (const segment of track.segments)
      if (segment.length === 1) draw(fixMark, segment[0], I, [size, size, size]);
    label?.("实测航迹 · 最新定位点", newest);
  }
  function receiveLine(observation) {
    const bounds = observation?.iq_frequency_shift_hz_bounds;
    if (bounds?.[0] > 0) return approachingLine;
    if (bounds?.[1] < 0) return recedingLine;
    return sightRay;
  }
  function drawVerifiedFlightFixes(history, scaleFactor, radius) {
    for (const epoch of history) {
      if (epoch.capture?.selection && epoch.navigationOrbits.size >= 4 &&
          epoch.solution.status === "available" && epoch.solution.rank === 4 && epoch.solution.position_enu_m)
        draw(fixMark, scale(epoch.solution.position_enu_m, scaleFactor), I, [radius, radius, radius]);
    }
  }
  function drawNavigationProjection(origin, projection) {
    if (origin && projection && earthFrameTransform)
      draw(
        projectionMark,
        origin,
        projection.basis_vectors_ecef_m.map(earthFrameTransform.vectorToENU),
      );
  }
  function vacuumRay(epoch, observation, modeledPath) {
    if (!earthFrameTransform) return null;
    const event = epoch.arrivalMotion?.get(
      observation?.code5_allocation_sha256,
    );
    const path = event?.vacuum_path ?? modeledPath;
    return path?.status === "available"
      ? {
          source: earthFrameTransform(path.emission_in_receive_frame_ecef_m),
          receiver: earthFrameTransform(path.receiver_at_arrival_ecef_m),
          rangeDifference: event?.pss_minus_moving_path_m,
          label:
            epoch.capture?.epoch_model === movingPss
              ? " · 同步峰传播路径"
              : " · 真空光路对照",
        }
      : null;
  }
  const rim = new Shape(),
    boundaryShape = new Shape(),
    lockRingShape = new Shape();
  for (let i = 0; i < 64; i++) {
    const point = (j) => [
      Math.cos((TAU * j) / 64),
      Math.sin((TAU * j) / 64),
      0,
    ];
    rim.line(point(i), point(i + 1), [1, 0.73, 0.29]);
    boundaryShape.line(point(i), point(i + 1), rangeColor);
    lockRingShape.line(point(i), point(i + 1), TEAL);
  }
  const attitudeRim = lineMesh(rim);
  const peakOutline = new Shape();
  const corners = [
    [0, 1, 0],
    [1, 0, 0],
    [0, -1, 0],
    [-1, 0, 0],
  ];
  corners.forEach((p, i) => peakOutline.line(p, corners[(i + 1) % 4], PINK));
  const peakDiamond = lineMesh(peakOutline);
  const boundaryRing = lineMesh(boundaryShape);
  const radiusLine = unitLine(rangeColor);
  const lockRing = lineMesh(lockRingShape);
  let pattern, portFace, portModel;
  function portPattern(model) {
    if (pattern) painter.release(pattern);
    if (portFace) painter.release(portFace);
    pattern = portFace = null;
    portModel = model;
    if (!model) return;
    const shell = new Shape(),
      face = new Shape();
    function point(az, theta) {
      const d = [
        Math.sin(theta) * Math.cos(az),
        Math.sin(theta) * Math.sin(az),
        Math.cos(theta),
      ];
      return scale(d, Math.sqrt(model.port.relativePower(d)));
    }
    const rings = 12,
      segments = 48;
    for (let j = 0; j < rings; j++)
      for (let i = 0; i < segments; i++) {
        const a = (TAU * i) / segments,
          t = ((j + 1) * Math.PI) / (2 * rings),
          pt = point(a, t);
        shell.line(
          pt,
          point((TAU * (i + 1)) / segments, t),
          [0.17, 0.64, 0.54],
        );
        if (i % 3 === 0)
          shell.line(
            pt,
            point(a, (j * Math.PI) / (2 * rings)),
            [0.26, 0.79, 0.65],
          );
      }
    const values = model.port.field,
      p = model.params;
    for (let i = 1; i < values.length; i++) {
      const x0 = p.widthM * ((i - 1) / (values.length - 1) - 0.5),
        x1 = p.widthM * (i / (values.length - 1) - 0.5);
      const y = p.heightM / 2,
        amp = (values[i] + values[i - 1]) / 2,
        c = [0.35 + 0.65 * amp, 0.25 + 0.5 * amp, 0.12];
      face.triangle([x0, -y, 0], [x1, -y, 0], [x1, y, 0], c);
      face.triangle([x0, -y, 0], [x1, y, 0], [x0, y, 0], c);
    }
    pattern = lineMesh(shell);
    portFace = mesh(face, "triangles");
  }
  function drawMount(m, last, cam, width, height) {
    const p = portModel.params;
    // Centre the GPU data on the clamp before converting to float; preserve
    // metric proportions even when the aircraft is far from the launch site.
    const length = Math.max(p.spanM, p.widthM, p.heightM);
    const local = (v) => scale(sub(v, m.base), 1 / length);
    const tip = local(m.position),
      centre = add(scale(tip, 0.71), scale(m.axes[2], 0.21));
    const cp = Math.cos(cam.pitch),
      back = [
        cp * Math.cos(cam.yaw),
        cp * Math.sin(cam.yaw),
        Math.sin(cam.pitch),
      ];
    const eye = add(
      centre,
      scale(back, cam.zoom * 2.0 * Math.max(1, height / width)),
    );
    const front = scale(back, -1),
      right = unit(cross(front, I[2])),
      up = cross(right, front);
    painter.camera(eye, right, up, front, width, height);
    const line = (buffer, a, b) => draw(buffer, a, [I[0], I[1], sub(b, a)]);
    const labels = [];
    const label = (name, v, packet) => {
      const d = sub(v, eye),
        z = dot(d, front);
      if (z > 0)
        labels.push({
          name,
          packet,
          x: width / 2 + (1.05 * height * dot(d, right)) / z,
          y: height / 2 - (1.05 * height * dot(d, up)) / z,
        });
    };
    const nodes = m.points.map(local);
    if (m.rigidTip) line(trailHead, nodes[0], local(m.rigidTip));
    nodes.forEach((node, i) => {
      if (i) line(supportLine, nodes[i - 1], node);
      draw(fixMark, node, I, [0.012, 0.012, 0.012]);
    });
    draw(portFace, tip, m.axes, [1 / length, 1 / length, 1 / length]);
    draw(pattern, tip, m.axes, [0.6, 0.6, 0.6]);
    label("支架固支端", nodes[0]);
    label("波导口面中心", tip);
    const load = m.normalLoadN ?? m.normalImpulseNs;
    if (load != null && load !== 0) {
      const vector = scale(m.bendingAxis, 0.48 * Math.sign(load));
      const end = add(tip, vector);
      line(recedingLine, tip, end);
      const wing = scale(m.axes[0], 0.055);
      // Choose a transverse wing even if the installed port is rotated.
      const side =
        Math.abs(dot(m.axes[0], m.bendingAxis)) < 0.8
          ? wing
          : scale(m.axes[1], 0.055);
      const base = add(tip, scale(vector, 0.82));
      line(recedingLine, end, add(base, side));
      line(recedingLine, end, sub(base, side));
      label(
        m.normalLoadN == null
          ? "等效冲量 " + load.toPrecision(3) + " N·s"
          : "弯曲载荷 " + load.toFixed(3) + " N",
        end,
      );
    }
    if (!last) return labels;
    const angle = last.poseReception?.attitude_limit_rad;
    if (angle != null && (!last.code5Mode || m !== last.mount)) {
      const radius = 0.74,
        width = radius * Math.sin(angle);
      const centre = add(tip, scale(m.axes[2], radius * Math.cos(angle)));
      if (angle === Math.PI)
        draw(ellipse, tip, m.axes, [radius, radius, radius]);
      else draw(attitudeRim, centre, m.axes, [width, width, 1]);
      for (const side of [-1, 1])
        line(supportLine, tip, add(centre, scale(m.axes[0], side * width)));
      label(
        last.code5Mode ? "到达时姿态转角界" : "姿态转角界",
        add(centre, scale(m.axes[0], width)),
      );
    }
    const hits = new Map(
      last.observations.map((o) => [o.display_object ?? o.name, o]),
    );
    for (const [name, link] of last.aperture.links) {
      if (last.code5Mode && !last.enabledEmitters?.has(name)) continue;
      const response = last.code5Mode ? link.pssReception : link;
      if (!response) continue;
      const state = last.poseReception?.channels.get(name);
      const uncertain = state === "unresolved";
      if (!response.aboveHorizon && !uncertain) continue;
      const start = last.code5Mode ? local(link.pssMount.position) : tip;
      const end = add(start, scale(response.direction, 0.83));
      const hit = hits.get(name),
        packet = packetLink(last, hit, name);
      const selected = packet && packet.traceId === last.capture.selectedTrace;
      line(
        modeledPassWithoutCapture(last, name)
          ? modelOnlyRay
          : selected || uncertain
            ? supportLine
            : hits.has(name)
              ? receiveLine(hits.get(name))
              : missedLine,
        start,
        end,
      );
      label(
        name +
          receptionLabel(last, name, hits.has(name)) +
          (uncertain
            ? " · 界内待定"
            : last.code5Mode && state === "passes"
              ? " · 界内通过"
              : last.code5Mode && state === "excluded"
                ? " · 界内排除"
                : "") +
          (selected ? " · 已选同步峰" : ""),
        end,
        packet,
      );
    }
    return labels;
  }
  function frame(m, s, cam, history = [], support = null, viewport = null) {
    if (!viewport) aircraftHit = null;
    const width = viewport?.width ?? canvas.clientWidth,
      height = viewport?.height ?? canvas.clientHeight;
    if (!width || !height) return;
    if (cam.mode === "mission") {
      const labels =
        frame(m, s, { ...cam, mode: "pursuit" }, history, support) ?? [];
      const last = history.at(-1);
      const archive = cam.globeArchive;
      if (!last && !archive) return labels;
      // The animated sky is evaluated at the playhead. The inset's evidence
      // overlays remain at the last receiver latch.
      const box = {
        width: Math.min(400, Math.max(140, width * 0.3)),
        height: Math.min(255, Math.max(115, height * 0.33)),
        y: 12,
      };
      box.x = width - box.width - 12;
      const globeCamera = {
        mode: "orbital", yaw: -1.04, pitch: 1.17, zoom: 0.86, geoid: cam.geoid,
        snapshotOnly: true, orbitLayer: cam.orbitLayer, passiveScene: cam.passiveScene,
      };
      const drawSnapshot = () => archive
        ? preview(globeCamera, archive.satellites, [], null, [], archive.constellation, box)
        : frame(m, cam.passiveScene || cam.usbAttitude ? s : last.truth, globeCamera, [last],
          cam.passiveScene || cam.usbAttitude ? support : last.mount, box);
      const globeLabels = painter.software
        ? painter.snapshot(box, [last, last?.constellation, archive?.satellites, archive?.constellation,
          cam.geoid, geoidSurface, cam.orbitLayer, cam.passiveScene], drawSnapshot)
        : drawSnapshot();
      // The beam centre can be below the pursuit camera's field of view.
      // Its inset label stays attached to the same projected Earth point.
      const groundLabels = new Set(
        last?.groundMarkers?.map((marker) => marker.label),
      );
      for (const tag of globeLabels ?? []) {
        if (
          groundLabels.has(tag.name) &&
          tag.x >= 0 &&
          tag.x <= box.width &&
          tag.y >= 0 &&
          tag.y <= box.height &&
          !labels.some(
            (l) =>
              l.name === tag.name &&
              l.x >= 0 &&
              l.x <= width &&
              l.y >= 0 &&
              l.y <= height,
          )
        )
          labels.push({
            ...tag,
            x: box.x + tag.x,
            y: height - box.y - box.height + tag.y,
          });
      }
      painter.resetViewport();
      return labels;
    }
    const ratio = painter.software ? 1 : Math.min(devicePixelRatio, 2),
      w = Math.round(width * ratio),
      h = Math.round(height * ratio);
    if (!viewport && (canvas.width !== w || canvas.height !== h)) {
      canvas.width = w;
      canvas.height = h;
    }
    const left = Math.round((viewport?.x || 0) * ratio),
      bottom = Math.round((viewport?.y || 0) * ratio);
    painter.begin(left, bottom, w, h, !!viewport);
    const last = history.at(-1);
    if (cam.mode === "mount")
      return support && portModel
        ? drawMount(
            support,
            last?.availableAt === s.t ? last : null,
            cam,
            width,
            height,
          )
        : [];
    const insetPose = cam.mode === "source-pose" ? last.sourcePose : null;
    const insetPoints =
      insetPose &&
      [
        { offset: [0, 0, 0], covariance: insetPose.covariance },
        {
          offset: insetPose.referenceOffset,
          covariance: insetPose.referenceCovariance,
        },
        { offset: insetPose.searchOffset },
        ...(insetPose.latchOffsets ?? []),
      ].filter((p) => p.offset);
    const orbital = cam.mode === "orbital" && !!last && !!earth;
    const overview = cam.mode === "route",
      fixView = (cam.mode === "fix" || cam.mode === "height") && !!last;
    const column = cam.mode === "height" ? last?.heightColumn : null;
    const heightPoints = column
      ? [
          column.fix,
          column.ellipsoid,
          ...(column.geoid ? [column.geoid] : []),
          ...(column.heightBounds ?? []),
          ...(column.heightSigmaBounds ?? []),
          ...(column.referenceHeightBounds ?? []),
        ]
      : [];
    if (fixView) s = last.truth;
    const solution = last?.solution,
      fix = solution?.position_enu_m;
    const trace = last?.capture?.selectedTrace;
    const selectedObservation =
      trace && last.observations.find((row) => row.traceId === trace);
    const selectedResponse =
      last?.sourcePose?.selectedRangeResponse ??
      (selectedObservation &&
        solution?.uncertainty.local_projection?.range_responses.find(
          (r) => r.name === selectedObservation.name,
        ));
    const seed =
      cam.mode === "fix" &&
      last?.groundMarkers?.find(
        (marker) => marker.role === "numerical_initialization_only",
      );
    const comparison = seed
      ? [seed.position, last.receiverPosition, fix].filter(Boolean)
      : [];
    const comparisonCenter =
      seed &&
      I.map((_, i) => {
        const values = comparison.map((p) => p[i]);
        return (Math.min(...values) + Math.max(...values)) / 2;
      });
    const comparisonRadius = seed
      ? Math.max(
          ...comparison.map((p) => Math.hypot(...sub(p, comparisonCenter))),
        )
      : 0;
    const fixExtent =
      fixView && fix
        ? Math.max(
            solution.uncertainty.axes[0],
            last.receiverPosition
              ? Math.hypot(...sub(fix, last.receiverPosition))
              : 0,
          )
        : 0;
    const centre = insetPose
      ? I.map((_, i) => {
          const values = insetPoints.map((p) => p.offset[i]);
          return (Math.min(...values) + Math.max(...values)) / 2;
        })
      : orbital
        ? earthCentre
        : overview
          ? [m.radius, 0, m.height * 0.46]
          : column
            ? [0, 1, 2].map((i) => {
                const v = heightPoints.map((p) => p[i]);
                return (Math.max(...v) + Math.min(...v)) / 2;
              })
            : comparisonCenter
              ? comparisonCenter
              : fixView && fix
                ? last.receiverPosition
                  ? scale(add(fix, last.receiverPosition), 0.5)
                  : fix
                : s.position;
    let yaw = cam.yaw,
      pitch = cam.pitch;
    const comparisonOffset =
      insetPose?.referenceOffset ??
      insetPose?.latchOffsets?.find((p) => Math.hypot(...p.offset) > 0)?.offset;
    if (comparisonOffset && cam.recordFocus) {
      // Face the actual comparison plane initially. An orbit drag then rotates
      // the inset by the same angular increment as the globe.
      const offset = comparisonOffset;
      let normal = cross(offset, insetPose.searchOffset ?? I[2]);
      if (!Math.hypot(...normal)) normal = cross(offset, I[0]);
      if (Math.hypot(...normal)) {
        yaw += Math.atan2(normal[1], normal[0]) - cam.recordFocus.yaw;
        pitch = Math.max(
          -1.56,
          Math.min(
            1.56,
            pitch -
              cam.recordFocus.pitch +
              Math.atan2(normal[2], Math.hypot(normal[0], normal[1])),
          ),
        );
      }
    }
    const cp = Math.cos(pitch);
    const back = [cp * Math.cos(yaw), cp * Math.sin(yaw), Math.sin(pitch)];
    const front = scale(back, -1),
      right = unit(cross(front, I[2])),
      up = cross(right, front);
    const globeDistance = 18.4 * Math.max(1, height / width);
    const baseDistance =
      insetPose
        ? (insetPose.referenceOffset ? 3 : 4) *
          Math.max(
            1,
            ...insetPoints.map(({ offset, covariance: axes }) => {
              return (
                Math.hypot(...sub(offset, centre)) +
                Math.max(0, ...(axes ?? []).map((axis) => Math.hypot(...axis)))
              );
            }),
          )
        : orbital
          ? globeDistance
          : overview
            ? Math.max(m.radius * 3.9, m.height * 2.7) *
              Math.max(1, height / width)
            : fixView
              ? (column
                  ? Math.max(
                      2,
                      ...heightPoints.map(
                        (v) => 3.4 * Math.hypot(...sub(v, centre)),
                      ),
                    )
                  : Math.max(5, 3.1 * fixExtent, 3.4 * comparisonRadius)) *
                Math.max(1, height / width)
              : cam.mode === "pursuit"
                ? Math.min(24, 6.8 + 0.35 * s.position[2])
                : 6.8;
    const distance = baseDistance * cam.zoom;
    const eye = add(centre, scale(back, distance));
    painter.camera(eye, right, up, front, width, height);
    function labelPoint(labels, name, p, packet) {
      const d = sub(p, eye),
        z = dot(d, front);
      if (z > 0)
        labels.push({
          name,
          packet,
          x: width / 2 + (1.05 * height * dot(d, right)) / z,
          y: height / 2 - (1.05 * height * dot(d, up)) / z,
        });
    }
    function drawResponse(labels, origin) {
      if (!origin || !selectedResponse || !earthFrameTransform) return;
      const delta = earthFrameTransform.vectorToENU(
        selectedResponse.displacement_ecef_m,
      );
      const tip = add(origin, delta);
      draw(sightRay, origin, [I[0], I[1], delta]);
      draw(
        boundaryRing,
        tip,
        [right, up, back],
        [distance * 0.007, distance * 0.007, 1],
      );
      labelPoint(labels, selectedResponse.name + " · +1σ 位置响应", tip);
    }
    function drawReferenceBoundary(labels, fixPoint, reference, check) {
      if (
        !fixPoint ||
        !reference ||
        check?.status !== "available" ||
        !(check.radial_boundary_m > 0)
      )
        return;
      const delta = sub(reference, fixPoint);
      const length = Math.hypot(...delta);
      if (!(length > 0 && Number.isFinite(length))) return;
      const radius = delta.map((v) => (v / length) * check.radial_boundary_m);
      const edge = add(fixPoint, radius);
      draw(radiusLine, fixPoint, [I[0], I[1], radius]);
      draw(
        boundaryRing,
        edge,
        [right, up, back],
        [distance * 0.009, distance * 0.009, 1],
      );
      labelPoint(
        labels,
        "伪距解 1σ 边界 · " + check.radial_boundary_m.toFixed(2) + " m",
        edge,
      );
    }
    if (column) {
      const labels = [];
      const size = distance * 0.022;
      const base = column.geoid ?? column.ellipsoid;
      draw(supportLine, base, [I[0], I[1], sub(column.fix, base)]);
      // Both ruler heights use the fix's vertical. The projected survey
      // interval has no horizontal coordinate in the receiver log.
      for (const [bounds, label, ink, side] of [
        [column.heightBounds, column.heightLabel, sightRay, 1],
        [column.heightSigmaBounds, column.heightSigmaLabel, supportLine, 0],
        [
          column.referenceHeightBounds,
          column.referenceHeightLabel,
          rangeDifferenceLine,
          -1,
        ],
      ]) {
        if (!bounds) continue;
        const [low, high] = bounds.map((p) =>
          add(p, scale(right, side * 3 * size)),
        );
        draw(ink, low, [I[0], I[1], sub(high, low)]);
        for (const point of [low, high])
          draw(ink, sub(point, scale(right, size * 0.5)), [
            I[0],
            I[1],
            scale(right, size),
          ]);
        labelPoint(labels, label, high);
      }
      for (const [name, point, marker] of [
        [last.sourcePose?.name ?? "导航位置", column.fix, fixMark],
        ["WGS84 椭球", column.ellipsoid, sightRay],
        ["EGM2008 水准面", column.geoid, missedLine],
      ]) {
        if (!point) continue;
        if (marker === fixMark) draw(marker, point, I, [size, size, size]);
        else
          draw(marker, sub(point, scale(right, size)), [
            I[0],
            I[1],
            scale(right, 2 * size),
          ]);
        labelPoint(labels, name, point);
      }
      if (column.heightSigmaBounds && selectedResponse) {
        const normal = unit(sub(column.heightSigmaBounds[1], column.fix));
        const delta = scale(normal, selectedResponse.ellipsoidal_height_m);
        const tip = add(column.fix, delta);
        draw(sightRay, column.fix, [I[0], I[1], delta]);
        labelPoint(labels, selectedResponse.name + " · +1σ 椭球高响应", tip);
      }
      return labels;
    }
    if (insetPose) {
      const labels = [];
      function axis(name, v, glyph) {
        const end = scale(v, distance * 0.23),
          rel = sub(end, eye),
          z = dot(rel, front);
        draw(glyph, [0, 0, 0], [I[0], I[1], end]);
        labels.push({
          name,
          x: width / 2 + (1.05 * height * dot(rel, right)) / z,
          y: height / 2 - (1.05 * height * dot(rel, up)) / z,
        });
      }
      if (insetPose.covariance)
        draw(
          insetPose.primaryNavigation ? rangeEllipse : ellipse,
          [0, 0, 0],
          insetPose.covariance,
        );
      drawNavigationProjection([0, 0, 0], insetPose.navigationProjection);
      if (insetPose.primaryNavigation) drawResponse(labels, [0, 0, 0]);
      draw(fixMark, [0, 0, 0], I, Array(3).fill(distance * 0.02));
      if (insetPose.latchOffsets?.length) {
        labelPoint(labels, "同步峰天线", [0, 0, 0]);
        for (const { offset, tick, covariance } of insetPose.latchOffsets) {
          if (covariance) draw(ellipse, offset, covariance);
          if (Math.hypot(...offset) > 0) {
            draw(supportLine, [0, 0, 0], [I[0], I[1], offset]);
            draw(fixMark, offset, I, Array(3).fill(distance * 0.015));
          }
          labelPoint(labels, "锁存天线 · tick " + tick, offset);
        }
      }
      if (insetPose.referenceOffset) {
        const offset = insetPose.referenceOffset;
        drawNavigationProjection(offset, insetPose.referenceProjection);
        if (insetPose.referenceProjection) drawResponse(labels, offset);
        draw(rangeDifferenceLine, [0, 0, 0], [I[0], I[1], offset]);
        draw(fixMark, offset, I, Array(3).fill(distance * 0.015));
        if (insetPose.referenceCovariance)
          draw(
            insetPose.primaryNavigation ? ellipse : rangeEllipse,
            offset,
            insetPose.referenceCovariance,
          );
        labelPoint(
          labels,
          insetPose.primaryNavigation
            ? "导航解"
            : insetPose.referenceShortLabel,
          [0, 0, 0],
        );
        labelPoint(
          labels,
          insetPose.primaryNavigation
            ? insetPose.referenceShortLabel
            : "导航解",
          offset,
        );
        drawReferenceBoundary(
          labels,
          insetPose.primaryNavigation ? [0, 0, 0] : offset,
          insetPose.primaryNavigation ? offset : [0, 0, 0],
          insetPose.ellipsoidCheck,
        );
        if (insetPose.searchOffset) {
          const antenna = insetPose.primaryNavigation ? offset : [0, 0, 0];
          draw(missedLine, antenna, [
            I[0],
            I[1],
            sub(insetPose.searchOffset, antenna),
          ]);
          draw(
            fixMark,
            insetPose.searchOffset,
            I,
            Array(3).fill(distance * 0.012),
          );
          labelPoint(labels, "H3 起点", insetPose.searchOffset);
        }
      }
      insetPose.body?.forEach((v, i) =>
        axis("机体 " + "XYZ"[i], v, missedLine),
      );
      insetPose.antenna?.forEach((v, i) =>
        axis("天线 " + "XYZ"[i], v, sightRay),
      );
      return labels;
    }
    if (orbital) {
      globeRay = {
        eye,
        front,
        right,
        up,
        width,
        height,
        navigationRimRadius: distance * 0.009,
        flexureRimRadius: viewport ? 2 : 4.5,
        layer: last.constellation,
        orbit: cam.orbitLayer,
      };
      drawEarth(cam.geoid);
      if (!last.preview) drawFlightTrails(s, 1e-6, !cam.passiveScene);
      if (cam.dynamicTracking && !last.preview) drawVerifiedFlightFixes(history, 1e-6, distance * 0.002);
      const labels = [];
      const label = (name, p, packet, rangeEvidence) => {
        const delta = sub(p, eye),
          z = dot(delta, front);
        if (z <= 0) return;
        const o = normalizedEarth(eye),
          d = sub(normalizedEarth(p), o);
        const u = Math.max(0, Math.min(1, -dot(o, d) / dot(d, d)));
        if (Math.hypot(...add(o, scale(d, u))) < 1 - 1e-7) return;
        labels.push({
          name,
          packet,
          rangeEvidence,
          x: width / 2 + (1.05 * height * dot(delta, right)) / z,
          y: height / 2 - (1.05 * height * dot(delta, up)) / z,
        });
      };
      const observed =
        !cam.passiveScene && (last.preview || last.t === s.t || last.availableAt === s.t);
      drawConstellation(last.constellation, !!viewport, cam.orbitLayer);
      const selectedOrbit = cam.catalogueStar;
      const arrival = selectedOrbit?.arrival;
      if (selectedOrbit && selectedOrbit.layer === last.constellation && last.receiverPosition &&
          (arrival ? arrival.above : selectedOrbit.sight.look?.elevation_rad > 0)) {
        const origin = scale(arrival ? earthFrameTransform(arrival.receiver_ecef_m) : last.receiverPosition, 1e-6);
        const end = scale(earthFrameTransform(arrival ? arrival.emission_in_receive_frame_ecef_m : selectedOrbit.position), 1e-6);
        draw(modelOnlyRay, origin, [I[0], I[1], sub(end, origin)]);
        label(arrival ? "所选 OCM 至抵达天线的光路" : "所选 OCM 几何视线", scale(add(origin, end), 0.5));
      }
      const pose = last.preview ? null : s;
      const receiverPosition = last.preview
        ? null
        : cam.snapshotOnly || (observed && !last.code5Mode)
          ? last.receiverPosition
          : (support?.position ?? (last.code5Mode ? null : s.position));
      const size = distance * 0.003,
        receiver = receiverPosition ? scale(receiverPosition, 1e-6) : null;
      drawPassiveScene(cam.passiveScene, 1e-6, size, label);
      const hits = new Map(
        last.observations.map((o) => [o.display_object ?? o.name, o]),
      );
      for (const i of cam.passiveScene ? [] : last.constellation?.navigationRows ?? []) {
        const point = last.constellation.vertices.subarray(9 * i, 9 * i + 3);
        draw(
          attitudeRim,
          point,
          [right, up, back],
          [globeRay.navigationRimRadius, globeRay.navigationRimRadius, 1],
        );
      }
      if (pose) {
        const aircraftSize = distance * 0.017;
        const bodyPoint = scale(pose.position, 1e-6);
        if (!viewport) {
          const delta = sub(bodyPoint, eye), depth = dot(delta, front);
          if (depth > 0) aircraftHit = [
            width / 2 + 1.05 * height * dot(delta, right) / depth,
            height / 2 - 1.05 * height * dot(delta, up) / depth,
            Math.max(12, 1.3 * height * aircraftSize / depth),
          ];
        }
        draw(
          body,
          add(bodyPoint, scale(pose.basis[2], -0.38 * aircraftSize)),
          pose.basis,
          [aircraftSize, aircraftSize, aircraftSize],
        );
        label(
          !observed
            ? "无人机 · 飞行中"
            : fix
              ? "无人机 · 已定位"
              : "无人机 · 无导航解",
          bodyPoint,
        );
        if (observed && fix)
          draw(fixMark, scale(fix, 1e-6), I, [size, size, size]);
      }
      const marker = last.sourcePose && scale(last.sourcePose.position, 1e-6);
      if (marker) {
        draw(fixMark, marker, I, [size, size, size]);
        label(last.sourcePose.name, marker);
        if (last.sourcePose.reference) {
          const reference = scale(last.sourcePose.reference, 1e-6);
          draw(fixMark, reference, I, [size, size, size]);
          label(last.sourcePose.referenceLabel, reference);
        }
      }
      for (const marker of observed ? (last.groundMarkers ?? []) : []) {
        const ground = scale(marker.position, 1e-6);
        draw(fixMark, ground, I, [size, size, size]);
        label(marker.label, ground);
        if (marker.satellite) {
          const sat = scale(marker.satellite, 1e-6);
          draw(missedLine, ground, [I[0], I[1], sub(sat, ground)]);
        }
      }
      for (const arrival of last.arrivalMarkers ?? []) {
        const point = scale(arrival.position, 1e-6);
        draw(lockRing, point, [right, up, back], [size, size, 1]);
        label(arrival.label, point);
      }
      const lastTrackingWindow = !observed && cam.dynamicTracking && last.capture?.selection;
      for (const sat of observed || lastTrackingWindow ? last.satelliteStates : []) {
        const observation = hits.get(sat.name);
        const ray = vacuumRay(
          last,
          observation,
          last.aperture?.links.get(sat.name)?.pssPath,
        );
        const rayOrigin = ray
          ? scale(ray.receiver, 1e-6)
          : last.code5Mode
            ? null
            : receiver;
        const point = scale(sat.position, 1e-6);
        const rayEnd = ray ? scale(ray.source, 1e-6) : point;
        const hit = !!observation,
          above = last.code5Mode
            ? last.aperture?.links.get(sat.name)?.pssReception?.aboveHorizon
            : sat.snapshotLook?.elevation_rad > 0;
        const uncertain =
          last.poseReception?.channels.get(sat.name) === "unresolved";
        const packet = packetLink(last, observation, sat.name);
        const selected =
          packet && packet.traceId === last.capture.selectedTrace;
        if (
          rayOrigin &&
          (above || uncertain) &&
          (!last.code5Mode || last.enabledEmitters?.has(sat.name))
        )
          draw(
            modeledPassWithoutCapture(last, sat.name)
              ? modelOnlyRay
              : selected || uncertain
                ? supportLine
                : hit
                  ? receiveLine(hits.get(sat.name))
                  : missedLine,
            rayOrigin,
            [I[0], I[1], sub(rayEnd, rayOrigin)],
          );
        if (marker && (sat.geometry?.above_mask || sat.used))
          draw(
            sat.used || sat.geometry?.passes_nominal_link_model === true
              ? receiveLine(sat)
              : missedLine,
            marker,
            [I[0], I[1], sub(point, marker)],
          );
        draw(fixMark, point, I, [size, size, size]);
        if (
          last.firstPeak?.sources.length >= 4 &&
          atFirstOverlap(last, sat.name)
        )
          draw(peakDiamond, point, [right, up, back], [size * 4, size * 4, 1]);
        if (sat.commonLock)
          draw(lockRing, point, [right, up, back], [2 * size, 2 * size, 1]);
        if (
          last.preview ||
          above ||
          uncertain
        )
          label(
            sat.name +
              (last.preview && Number.isFinite(sat.geometry?.elevation_deg)
                ? " · 当地仰角 " + sat.geometry.elevation_deg.toFixed(2) + "°"
                : "") +
              (last.preview ? "" : receptionLabel(last, sat.name, hit)) +
              (lastTrackingWindow ? " · 观测历元 " + last.t + " s" : "") +
              (uncertain ? " · 界内待定" : "") +
              (selected ? " · 已选同步峰" : "") +
              (selected ? (ray?.label ?? "") : ""),
            point,
            sat.rawPacket ?? packet,
            sat.rangeEvidence,
          );
      }
      const sourceInset =
        last.sourcePose &&
        (last.sourcePose.latchOffsets?.length ||
          last.sourcePose.referenceOffset ||
          last.sourcePose.covariance ||
          last.sourcePose.body ||
          last.sourcePose.antenna);
      const detail = cam.heightInset && observed && !!last.heightColumn;
      const routeInset = cam.dynamicTracking && !last.preview && !detail;
      if (!cam.passiveScene && !cam.snapshotOnly && (receiver || sourceInset || detail)) {
        const box = {
          width: Math.min(320, Math.max(140, width * 0.3)),
          height: Math.min(205, Math.max(115, height * 0.31)),
          y: 12,
        };
        box.x = width - box.width - 12;
        const inner = frame(
          m,
          pose,
          {
            ...cam,
            mode: routeInset ? "route" : detail
              ? "height"
              : sourceInset
                ? "source-pose"
                : observed
                  ? "fix"
                  : "follow",
            pitch: routeInset ? 0.82 : detail ? 0.18 : cam.pitch,
            zoom: 1,
          },
          routeInset || observed ? history : [],
          support,
          box,
        );
        if (detail || sourceInset)
          for (const label of inner ?? [])
            labels.push({
              ...label,
              x: box.x + label.x,
              y: height - box.y - box.height + label.y,
            });
        painter.resetViewport();
      }
      return labels;
    }
    if (cam.mode === "pursuit") {
      const centre = s.position.map((x, i) =>
        i === 2 ? 0 : 20 * Math.round(x / 20),
      );
      drawStyled(floorMesh, { depthOffset: true }, centre);
      draw(floorLines, centre);
    } else draw(grid);
    if (cam.hideAircraft) return [];
    if (!fixView && (!cam.hardware || cam.hybrid || cam.measuredTrack)) {
      drawFlightTrails(cam.measuredTrack ? cam.simState ?? s : s, 1, !cam.passiveScene);
      if (cam.dynamicTracking) drawVerifiedFlightFixes(history, 1, overview ? distance * 0.012 : 0.42);
    }
    // The mesh is a schematic centred on the simulated reference point. Its
    // clearance in drawing units places the landing gear on the launch pad.
    const nominalSize = m.airframe
      ? m.airframe.params.armM / Math.hypot(0.68, 0.73)
      : 1;
    // Keep the drawing scale fixed while the user moves the camera.
    const size =
      cam.mode === "pursuit"
        ? Math.max(nominalSize, baseDistance * 0.13)
        : overview
          ? Math.max(1, baseDistance * 0.022)
          : viewport
            ? Math.max(nominalSize, baseDistance * 0.035)
            : nominalSize;
    const bodyOrigin = add(s.position, scale(s.basis[2], -0.38 * size));
    if (!viewport) {
      const delta = sub(bodyOrigin, eye), depth = dot(delta, front);
      if (depth > 0) aircraftHit = [
        width / 2 + 1.05 * height * dot(delta, right) / depth,
        height / 2 - 1.05 * height * dot(delta, up) / depth,
        Math.max(14, 1.3 * height * size / depth),
      ];
    }
    draw(body, bodyOrigin, s.basis, [size, size, size]);
    for (const end of [-1, 1])
      for (const side of [-1, 1]) {
        const local = [end * 0.68, side * 0.73, -0.2];
        const hub = s.basis.reduce(
          (p, v, i) => add(p, scale(v, local[i] * size)),
          bodyOrigin,
        );
        const angle = (s.phase === "已着陆" ? 0 : s.t * 24) * end * side;
        const c = Math.cos(angle),
          d = Math.sin(angle);
        const axes = [
          add(scale(s.basis[0], c), scale(s.basis[1], d)),
          add(scale(s.basis[1], c), scale(s.basis[0], -d)),
          s.basis[2],
        ];
        draw(rotor, hub, axes, [size, size, size]);
        draw(disk, hub, s.basis, [size, size, size]);
        if (m.airframe && !overview && !cam.hardware) {
          const i = m.airframe.rotors.findIndex(
            ([x, y]) => Math.sign(x) === end && Math.sign(y) === side,
          );
          draw(supportLine, hub, [
            I[0],
            I[1],
            scale(
              s.basis[2],
              (-s.rotorThrustN[i] / m.airframe.params.maxThrustN) * size,
            ),
          ]);
        }
      }
    if (!fixView && !cam.passiveScene && s.sigma.every((v) => v !== null))
      draw(ellipse, s.position, I, s.sigma);
    const markerSize = overview ? distance * 0.006 : 0.23;
    if (cam.mode !== "pursuit")
      drawPassiveScene(cam.passiveScene, 1, markerSize, null, null, false);
    for (const e of fixView ? [last] : history) {
      const point = e.solution.position_enu_m;
      if (point) draw(fixMark, point, I, [markerSize, markerSize, markerSize]);
    }
    if (cam.mode === "pursuit") {
      const labels = [];
      labelPoint(labels, cam.hardware ? "无人机 · " + cam.hardware : "无人机", s.position);
      drawPassiveScene(cam.passiveScene, 1, markerSize,
        (name, point) => labelPoint(labels, name, point), distance * 0.33);
      if (cam.measuredTrack)
        drawMeasuredTrack(cam.measuredTrack, markerSize,
          (name, point) => labelPoint(labels, name, point));
      if (cam.gnssScene) {
        const { antenna, estimate, links } = cam.gnssScene;
        if (estimate) {
          drawPositionEstimate(estimate, antenna, markerSize);
          labelPoint(labels, "IQ 伪距定位", estimate);
        }
        for (const link of links) {
          const span = scale(unit(sub(link.point, antenna)), distance * 0.33);
          draw(link.used ? sightRay : missedLine, antenna, [I[0], I[1], span]);
          labelPoint(labels, link.name + (link.used ? " · 参与" : " · 下行"), add(antenna, span));
        }
      }
      if (support && portFace && (m.airframe || cam.hardware)) {
        // The camera enlarges the aircraft. Apply the same body scale and
        // origin to the bracket and port; measured epoch rays stay in ENU.
        const enlargement = size / nominalSize;
        const mounted = (v) =>
          add(bodyOrigin, scale(sub(v, s.position), enlargement));
        const nodes = support.points.map(mounted);
        for (let i = 1; i < nodes.length; i++)
          draw(supportLine, nodes[i - 1], [
            I[0],
            I[1],
            sub(nodes[i], nodes[i - 1]),
          ]);
        const tip = nodes.at(-1);
        draw(portFace, tip, support.axes, [
          enlargement,
          enlargement,
          enlargement,
        ]);
        labelPoint(labels, "机载天线", tip);
      }
      // Each modeled ray joins the emission event and its moving receiver
      // in the reception ECEF basis. Its local display length is shortened.
      // A source may contribute voltage at the first overlap peak without
      // yielding a verified packet. Show its modeled PSS direction separately.
      if (!cam.passiveScene && last?.firstPeak?.sources.length >= 4 && s.t === last.availableAt) {
        for (const name of last.firstPeak.sources) {
          if (last.decodedObjects.has(name)) continue;
          const ray = vacuumRay(
            last,
            null,
            last.aperture?.links.get(name)?.pssPath,
          );
          if (!ray) continue;
          const tip = scale(
            unit(sub(ray.source, ray.receiver)),
            distance * 0.33,
          );
          draw(modelOnlyRay, ray.receiver, [I[0], I[1], tip]);
          labelPoint(
            labels,
            name + " · 首个重叠峰 · 模型来向" +
              (last.parityAtSourceTick?.has(name) ? " · 同样点匿名峰校验失败" : ""),
            add(ray.receiver, tip),
          );
        }
      }
      let highest = null,
        highestPacket;
      for (const observation of !cam.passiveScene && last?.receiverPosition &&
      s.t === last.availableAt
        ? last.code5Mode
          ? last.packets
          : last.observations
        : []) {
        if (last.code5Mode && !observation.display_object) continue;
        const selected =
          !!last.capture?.selectedTrace &&
          observation.traceId === last.capture.selectedTrace;
        const ray = vacuumRay(
          last,
          observation,
          last.aperture?.links.get(observation.display_object)?.pssPath,
        );
        if (last.code5Mode && !ray) continue;
        const start = ray?.receiver ?? last.receiverPosition;
        const source = ray?.source ?? observation.satellite_enu_m;
        const tip = scale(unit(sub(source, start)), distance * 0.33);
        draw(selected ? supportLine : receiveLine(observation), start, [
          I[0],
          I[1],
          tip,
        ]);
        const scan =
          last.capture?.reception_policy === "fixed_single_adc_dwells"
            ? last.capture.sequentialReception?.fixed_schedule
                ?.first_four_fleet_scan
            : null;
        const order = firstFourOrder(
          scan,
          observation.fleet_number,
          observation.code5_allocation_sha256,
          observation.pss_receive_tick,
        );
        const overlap = atFirstOverlap(last, observation.display_object);
        if (overlap || order !== null) {
          const marker = add(start, scale(tip, 0.7));
          draw(
            rangeDifferenceLine,
            sub(marker, scale(right, distance * 0.009)),
            [I[0], I[1], scale(right, distance * 0.018)],
          );
          labelPoint(
            labels,
            "fleet " +
              observation.fleet_number +
              (order !== null ? " · 驻留第 " + order + " 颗" : "") +
              (overlap ? " · 首个重叠峰" : ""),
            marker,
            packetLink(last, observation),
          );
        }
        if (selected) {
          const eventLink = last.aperture?.links.get(
            observation.display_object,
          );
          const eventMount = eventLink?.pssMount;
          const sky = eventLink?.pssReception?.arrivalSky;
          if (ray && sky) {
            const direction = unit(sub(source, start));
            const horizontal = sub(
              direction,
              scale(sky.upENU, dot(direction, sky.upENU)),
            );
            const radius = distance * 0.13;
            if (Math.hypot(...horizontal) > 8 * Number.EPSILON) {
              const level = unit(horizontal);
              let end = scale(level, radius);
              draw(missedLine, start, [I[0], I[1], end]);
              labelPoint(
                labels,
                "当地仰角 " +
                  ((sky.elevation_rad * 180) / Math.PI).toFixed(2) +
                  "°",
                add(start, end),
              );
              const steps = Math.ceil(
                Math.abs(sky.elevation_rad) / (Math.PI / 36),
              );
              for (let k = 1; k <= steps; k++) {
                const angle = (sky.elevation_rad * k) / steps;
                const next = add(
                  scale(level, radius * Math.cos(angle)),
                  scale(sky.upENU, radius * Math.sin(angle)),
                );
                draw(missedLine, add(start, end), [I[0], I[1], sub(next, end)]);
                end = next;
              }
            }
          }
          const sigma = eventMount?.bodyPositionSigmaM;
          if (ray && validPositionSigma(sigma)) {
            draw(antennaEllipse, eventMount.position, I, sigma);
            labelPoint(
              labels,
              "到达时天线平移 1σ",
              add(eventMount.position, [0, 0, sigma[2]]),
            );
          }
          const difference = ray?.rangeDifference;
          if (Number.isFinite(difference) && difference !== 0) {
            // Signed distance along this modeled ray. No independent 3D
            // receiver position follows from a single measured pseudorange.
            const along = unit(sub(start, source));
            const span = scale(along, difference);
            draw(rangeDifferenceLine, start, [I[0], I[1], span]);
            const across = cross(along, back);
            if (Math.hypot(...across) > 1e-8) {
              const cap = scale(
                unit(across),
                Math.min(Math.abs(difference) / 3, distance / 120),
              );
              for (const end of [start, add(start, span)])
                draw(rangeDifferenceLine, sub(end, scale(cap, 0.5)), [
                  I[0],
                  I[1],
                  cap,
                ]);
            }
          }
          const port = last.capture.portResponses?.get(
            observation.code5_allocation_sha256,
          );
          if (
            ray &&
            port?.boresight_enu?.length === 3 &&
            port.boresight_enu.every(Number.isFinite)
          ) {
            const axis = scale(port.boresight_enu, distance * 0.16);
            draw(supportLine, start, [I[0], I[1], axis]);
            const axes = last.aperture?.links.get(observation.display_object)
              ?.pssMount?.axes;
            const angle = last.poseReception?.attitude_limit_rad;
            if (axes && angle > 0) {
              const radius = distance * 0.16;
              if (angle === Math.PI)
                draw(ellipse, start, axes, [radius, radius, radius]);
              else {
                const rim = radius * Math.sin(angle);
                draw(
                  attitudeRim,
                  add(start, scale(axis, Math.cos(angle))),
                  axes,
                  [rim, rim, 1],
                );
              }
            }
            labelPoint(labels, "到达时天线法线", add(start, axis));
          }
          const residual = solution?.fit?.residuals.find(
            (r) => r.name === observation.name,
          );
          const voltage = port?.relative_voltage?.[-port.first_bin];
          const dwell = last.capture.sequentialReception?.dwells?.find(
            (r) =>
              r.file_pss_sample === observation.pss_receive_tick &&
              r.allocation_sha256 === observation.code5_allocation_sha256,
          );
          labelPoint(
            labels,
            "fleet " +
              observation.fleet_number +
              " · 所选同步峰" +
              (Number.isFinite(observation.pseudorange_m)
                ? ""
                : " · 已解码未测距") +
              (ray?.label ?? "") +
              (Number.isFinite(difference)
                ? " · 沿射线测距差 " + difference.toFixed(3) + " m"
                : "") +
              (residual
                ? " · 伪距拟合残差 " + residual.residual_m.toFixed(3) + " m"
                : "") +
              (Number.isFinite(voltage)
                ? " · 相对电压 " + voltage.toFixed(3)
                : "") +
              (last.capture.reception_policy === "fixed_single_adc_dwells"
                ? " · 驻留段直接解码"
                : dwell
                  ? dwell.verified
                    ? " · 分段复核通过"
                    : " · 分段未复现"
                  : ""),
            add(start, tip),
          );
        }
        if (!highest || tip[2] > highest.offset[2]) {
          highest = { offset: tip, start };
          highestPacket = packetLink(last, observation);
        }
      }
      if (highest)
        labelPoint(
          labels,
          "接收来向 · " + last.t + " s",
          add(highest.start, highest.offset),
          highestPacket,
        );
      if (last?.code5Mode && s.t === last.availableAt) {
        for (const marker of last.groundMarkers ?? []) {
          if (
            last.referenceDistances?.h3_m != null &&
            marker.role === "numerical_initialization_only"
          )
            draw(missedLine, last.receiverPosition, [
              I[0],
              I[1],
              sub(marker.position, last.receiverPosition),
            ]);
          draw(fixMark, marker.position, I, [
            markerSize,
            markerSize,
            markerSize,
          ]);
          labelPoint(labels, marker.label, marker.position);
        }
        if (last.solution.position_enu_m) {
          drawNavigationProjection(fix, solution.uncertainty.local_projection);
          drawResponse(labels, fix);
          draw(
            rangeEllipse,
            fix,
            solution.uncertainty.principal_directions_enu,
            solution.uncertainty.axes,
          );
          if (last.referenceDistances?.navigation_m != null)
            draw(rangeDifferenceLine, last.receiverPosition, [
              I[0],
              I[1],
              sub(last.solution.position_enu_m, last.receiverPosition),
            ]);
          drawReferenceBoundary(
            labels,
            fix,
            last.receiverPosition,
            last.referenceDistances?.navigation_ellipsoid,
          );
          labelPoint(
            labels,
            "Code 5 伪距解 · 天线相位中心" +
              (last.referenceDistances?.navigation_m != null
                ? " · 距模拟天线 " +
                  last.referenceDistances.navigation_m.toFixed(2) +
                  " m"
                : ""),
            last.solution.position_enu_m,
          );
        }
      }
      if (
        s.navPosition &&
        history.some((e) => e.corrected && e.appliedAt <= s.t)
      ) {
        if (s.navUncertainty)
          draw(
            fixEllipse,
            s.navPosition,
            s.navUncertainty.principal_directions_enu,
            s.navUncertainty.axes,
          );
        draw(fixMark, s.navPosition, I, [markerSize, markerSize, markerSize]);
        draw(supportLine, s.position, [
          I[0],
          I[1],
          sub(s.navPosition, s.position),
        ]);
        labelPoint(
          labels,
          s.navUncertainty ? "飞控导航位置 · 1σ" : "飞控导航位置",
          s.navPosition,
        );
      }
      return labels;
    }
    const fixRayLabels = [];
    if (
      last?.receiverPosition &&
      !column &&
      (fixView || s.t === last.availableAt)
    ) {
      for (const obs of last.observations) {
        const ray =
          last.code5Mode &&
          vacuumRay(
            last,
            obs,
            last.aperture?.links.get(obs.display_object)?.pssPath,
          );
        if (last.code5Mode && (!obs.display_object || !ray)) continue;
        const start = ray?.receiver ?? last.receiverPosition;
        const direction = unit(sub(ray?.source ?? obs.satellite_enu_m, start));
        // Finite arrows show direction only; markers are never placed at their tips.
        draw(
          receiveLine(obs),
          start,
          [I[0], I[1], direction],
          [1, 1, overview ? distance * 0.06 : fixView ? distance * 0.27 : 3.4],
        );
        if (fixView)
          fixRayLabels.push([
            obs.name,
            add(start, scale(direction, distance * 0.27)),
          ]);
      }
    }
    if (fixView) {
      const labels = [];
      if (last.mount && pattern) {
        draw(pattern, last.receiverPosition, last.mount.axes, [
          size * 0.55,
          size * 0.55,
          size * 0.55,
        ]);
        draw(portFace, last.receiverPosition, last.mount.axes);
      }
      if (seed) {
        const radius = 0.016 * distance;
        draw(fixMark, seed.position, I, [radius, radius, radius]);
        labelPoint(labels, seed.label, seed.position);
        if (fix)
          draw(missedLine, seed.position, [
            I[0],
            I[1],
            sub(fix, seed.position),
          ]);
      }
      if (last.receiverPosition)
        labelPoint(labels, "模拟接收机真值", last.receiverPosition);
      if (fix) {
        drawNavigationProjection(fix, solution.uncertainty.local_projection);
        drawResponse(labels, fix);
        draw(
          rangeEllipse,
          fix,
          solution.uncertainty.principal_directions_enu,
          solution.uncertainty.axes,
        );
        if (last.receiverPosition)
          draw(supportLine, last.receiverPosition, [
            I[0],
            I[1],
            sub(fix, last.receiverPosition),
          ]);
        labelPoint(labels, "四星以上导航解", fix);
        drawReferenceBoundary(
          labels,
          fix,
          last.receiverPosition,
          last.referenceDistances?.navigation_ellipsoid,
        );
      }
      for (const [name, tip] of fixRayLabels) labelPoint(labels, name, tip);
      return labels;
    }
  }
  const preview = (
    cam,
    satelliteStates,
    groundMarkers = [],
    sourcePose = null,
    arrivalMarkers = [],
    constellation = null,
    viewport = null,
  ) =>
    frame(null, null, { ...cam, mode: "orbital" }, [
      {
        preview: true,
        constellation,
        satelliteStates: satelliteStates ?? [],
        groundMarkers,
        sourcePose,
        arrivalMarkers,
        heightColumn: sourcePose?.heightColumn,
        observations: [],
      },
    ], null, viewport) || [];
  return {
    software: !!painter.software,
    route,
    frame,
    earthFrame,
    portPattern,
    preview,
    geoidGeometry,
    globePoint,
    satelliteAt,
    aircraftAt(x, y) {
      return !!aircraftHit && Math.hypot(x - aircraftHit[0], y - aircraftHit[1]) <= aircraftHit[2];
    },
  };
}
