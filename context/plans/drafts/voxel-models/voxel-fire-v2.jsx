import { useEffect, useRef, useState, useCallback } from "react";
import * as THREE from "three";

const DEFAULT_PARAMS = {
  // Grid
  gridSize: 0.09,
  gridWidth: 7,
  gridDepth: 7,
  gridHeight: 14,

  // Flame shape
  baseRadius: 2.8,
  taperPower: 1.6,
  densityThreshold: 0.38,

  // Noise
  noiseFreq: 1.8,
  noiseAmp: 0.6,
  scrollSpeed: 3.0,
  flickerSpeed: 4.0,

  // Billow — periodic surge/dissipate cycle
  billowFreq: 0.7,       // cycles per second
  billowDepth: 0.18,     // how much the threshold swings
  billowSharpness: 1.5,  // >1 = sharper surge, <1 = gradual

  // Lean — slow directional tilt, incommensurate with billow
  leanSpeed: 0.15,       // rotations per second (slow)
  leanAmount: 0.8,       // how far the flame leans (grid units offset)

  // Colors — classic pixel art fire palette
  // White-hot core → bright yellow body → orange band → red tips
  coreColor: [1.0, 0.97, 0.85],     // pale warm white (base hotspot)
  midColor: [1.0, 0.82, 0.12],      // bright golden yellow (main body)
  outerColor: [1.0, 0.45, 0.02],    // deep orange (transition)
  tipColor: [0.7, 0.08, 0.0],       // dark red (tips/wisps)
  emberColor: [0.9, 0.35, 0.04],    // orange embers

  // View-dependent coloring
  fresnelBlend: 0.25,  // 0 = pure view-dependent, 1 = pure radial

  // Ember particles
  emberRate: 4,
  maxEmbers: 40,
  emberLifetime: [0.3, 0.7],
  emberDrift: 2.2,
  emberSpiralSpeed: 3.0,
  emberNoiseAmp: 0.4,

  // Point light (environment only)
  lightIntensity: 2.2,
  lightRadius: 5.0,
  flickerIntensity: 0.2,
  lightColor: [1.0, 0.7, 0.3],
};

// --- Noise ---
function hash3(x, y, z) {
  let h = (x * 374761393 + y * 668265263 + z * 1274126177) | 0;
  h = ((h ^ (h >> 13)) * 1103515245) | 0;
  return (h & 0x7fffffff) / 0x7fffffff;
}
function smoothstep(t) { return t * t * (3 - 2 * t); }
function lerp(a, b, t) { return a + (b - a) * t; }

function valueNoise3D(x, y, z) {
  const ix = Math.floor(x), iy = Math.floor(y), iz = Math.floor(z);
  const fx = x - ix, fy = y - iy, fz = z - iz;
  const sx = smoothstep(fx), sy = smoothstep(fy), sz = smoothstep(fz);
  return lerp(
    lerp(lerp(hash3(ix,iy,iz), hash3(ix+1,iy,iz), sx),
         lerp(hash3(ix,iy+1,iz), hash3(ix+1,iy+1,iz), sx), sy),
    lerp(lerp(hash3(ix,iy,iz+1), hash3(ix+1,iy,iz+1), sx),
         lerp(hash3(ix,iy+1,iz+1), hash3(ix+1,iy+1,iz+1), sx), sy),
    sz
  );
}
function fbm(x, y, z, oct = 3) {
  let v = 0, a = 0.5, f = 1;
  for (let i = 0; i < oct; i++) {
    v += a * (valueNoise3D(x*f, y*f, z*f) - 0.5);
    a *= 0.5; f *= 2.0;
  }
  return v;
}

function Slider({ label, value, min, max, step, onChange, unit = "" }) {
  return (
    <div style={{ marginBottom: 7 }}>
      <div style={{ display: "flex", justifyContent: "space-between", fontSize: 10, marginBottom: 1 }}>
        <span style={{ color: "#9aa0ac", fontFamily: "monospace" }}>{label}</span>
        <span style={{ color: "#e8a848", fontFamily: "monospace" }}>
          {typeof value === "number" ? (step < 0.1 ? value.toFixed(2) : value.toFixed(1)) : value}{unit}
        </span>
      </div>
      <input type="range" min={min} max={max} step={step} value={value}
        onChange={e => onChange(parseFloat(e.target.value))}
        style={{ width: "100%", accentColor: "#e8a848", height: 3, cursor: "pointer" }} />
    </div>
  );
}

export default function VoxelFireV2() {
  const canvasRef = useRef(null);
  const stateRef = useRef(null);
  const frameRef = useRef(null);
  const paramsRef = useRef({ ...DEFAULT_PARAMS });
  const [params, setParams] = useState({ ...DEFAULT_PARAMS });
  const [autoRotate, setAutoRotate] = useState(true);
  const [showExport, setShowExport] = useState(false);
  const orbitRef = useRef(0);

  const updateParam = useCallback((key, val) => {
    setParams(prev => {
      const next = { ...prev, [key]: val };
      paramsRef.current = next;
      return next;
    });
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.0;

    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0x08090d);
    scene.fog = new THREE.FogExp2(0x08090d, 0.08);

    const camera = new THREE.PerspectiveCamera(45, 1, 0.1, 50);
    camera.position.set(0, 1.8, 4.5);
    camera.lookAt(0, 1.1, 0);

    // Ground
    const groundGeo = new THREE.PlaneGeometry(16, 16);
    const groundMat = new THREE.MeshStandardMaterial({ color: 0x12151b, roughness: 0.95 });
    const ground = new THREE.Mesh(groundGeo, groundMat);
    ground.rotation.x = -Math.PI / 2;
    scene.add(ground);

    // Back wall for light to hit
    const wallGeo = new THREE.PlaneGeometry(6, 4);
    const wallMat = new THREE.MeshStandardMaterial({ color: 0x1a1d24, roughness: 0.85 });
    const wall = new THREE.Mesh(wallGeo, wallMat);
    wall.position.set(0, 2, -1.8);
    scene.add(wall);

    // Torch pedestal
    const pedGeo = new THREE.CylinderGeometry(0.14, 0.19, 0.85, 6);
    const pedMat = new THREE.MeshStandardMaterial({ color: 0x36322e, roughness: 0.9, flatShading: true });
    const pedestal = new THREE.Mesh(pedGeo, pedMat);
    pedestal.position.y = 0.425;
    scene.add(pedestal);

    const bracketGeo = new THREE.CylinderGeometry(0.09, 0.13, 0.12, 6);
    const bracketMat = new THREE.MeshStandardMaterial({ color: 0x28241f, roughness: 0.7, metalness: 0.5, flatShading: true });
    const bracket = new THREE.Mesh(bracketGeo, bracketMat);
    bracket.position.y = 0.88;
    scene.add(bracket);

    // Ambient
    scene.add(new THREE.AmbientLight(0x141620, 0.25));

    // Fire point light
    const fireLight = new THREE.PointLight(0xffa830, 2, 5, 1.5);
    fireLight.position.set(0, 1.4, 0);
    scene.add(fireLight);

    // --- Flame core: instanced voxels (MeshBasicMaterial = self-lit) ---
    const maxCoreVoxels = 1200;
    const coreGeo = new THREE.BoxGeometry(1, 1, 1);
    const coreMat = new THREE.MeshBasicMaterial({ color: 0xffffff });
    const coreMesh = new THREE.InstancedMesh(coreGeo, coreMat, maxCoreVoxels);
    coreMesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    const coreColors = new THREE.InstancedBufferAttribute(new Float32Array(maxCoreVoxels * 3), 3);
    coreColors.setUsage(THREE.DynamicDrawUsage);
    coreMesh.instanceColor = coreColors;
    coreMesh.count = 0;
    scene.add(coreMesh);

    // --- Ember particles: also instanced, MeshBasicMaterial ---
    const maxEmbers = 80;
    const emberGeo = new THREE.BoxGeometry(1, 1, 1);
    const emberMat = new THREE.MeshBasicMaterial({ color: 0xffffff });
    const emberMesh = new THREE.InstancedMesh(emberGeo, emberMat, maxEmbers);
    emberMesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    const emberColors = new THREE.InstancedBufferAttribute(new Float32Array(maxEmbers * 3), 3);
    emberColors.setUsage(THREE.DynamicDrawUsage);
    emberMesh.instanceColor = emberColors;
    emberMesh.count = 0;
    scene.add(emberMesh);

    const embers = [];
    const dummy = new THREE.Object3D();
    let time = 0;
    let lastT = performance.now() / 1000;
    let spawnAcc = 0;

    stateRef.current = { renderer, scene, camera, coreMesh, coreColors, emberMesh, emberColors, embers, fireLight };

    function resize() {
      const c = canvas.parentElement;
      if (!c) return;
      renderer.setSize(c.clientWidth, c.clientHeight);
      camera.aspect = c.clientWidth / c.clientHeight;
      camera.updateProjectionMatrix();
    }
    resize();
    window.addEventListener("resize", resize);

    function animate() {
      frameRef.current = requestAnimationFrame(animate);
      const now = performance.now() / 1000;
      const dt = Math.min(now - lastT, 0.05);
      lastT = now;
      time += dt;

      const p = paramsRef.current;
      const gs = p.gridSize;
      const halfW = (p.gridWidth - 1) / 2;
      const halfD = (p.gridDepth - 1) / 2;
      const baseY = 0.94;

      // --- Camera orbit ---
      if (autoRotate) {
        orbitRef.current += dt * 0.35;
      }
      const dist = 4.2;
      camera.position.set(
        Math.sin(orbitRef.current) * dist,
        1.8,
        Math.cos(orbitRef.current) * dist
      );
      camera.lookAt(0, 1.15, 0);

      // ==========================================
      // FLAME CORE: evaluate density on 3D grid
      // ==========================================

      // Camera view direction in XZ plane (for view-dependent coloring)
      const camDirX = -camera.position.x;
      const camDirZ = -camera.position.z;
      const camDirLen = Math.sqrt(camDirX * camDirX + camDirZ * camDirZ);
      const camNX = camDirLen > 0.001 ? camDirX / camDirLen : 0;
      const camNZ = camDirLen > 0.001 ? camDirZ / camDirLen : 1;

      let coreCount = 0;

      // Billow: modulate density threshold on a cycle
      // Sine wave with sharpness control — pow(sin) concentrates the surge
      const billowPhase = time * p.billowFreq * Math.PI * 2;
      const billowRaw = Math.sin(billowPhase);
      // Sharpen: keep sign, apply power to absolute value
      const billowShaped = Math.sign(billowRaw) * Math.pow(Math.abs(billowRaw), p.billowSharpness);
      const billowOffset = billowShaped * p.billowDepth;

      // Lean: slow rotation that's incommensurate with billow
      // This offset shifts noise sampling so the flame tilts directionally
      const leanAngle = time * p.leanSpeed * Math.PI * 2;
      const leanX = Math.cos(leanAngle) * p.leanAmount;
      const leanZ = Math.sin(leanAngle) * p.leanAmount;

      for (let gy = 0; gy < p.gridHeight; gy++) {
        for (let gx = 0; gx < p.gridWidth; gx++) {
          for (let gz = 0; gz < p.gridDepth; gz++) {
            if (coreCount >= maxCoreVoxels) break;

            // Grid-relative coords centered on 0
            const lx = (gx - halfW);
            const lz = (gz - halfD);
            const ly = gy;

            // Height factor: 0 at base, 1 at top
            const ht = ly / (p.gridHeight - 1);

            // Tapered radius: wide at base, narrow at top
            const maxR = p.baseRadius * Math.pow(1.0 - ht, 1.0 / p.taperPower);
            const dist2D = Math.sqrt(lx * lx + lz * lz);

            // Cylindrical falloff
            if (maxR < 0.3) {
              if (dist2D > 0.8) continue;
            } else if (dist2D > maxR) {
              continue;
            }

            // Radial factor: 0 at center, 1 at edge
            const radialT = maxR > 0.01 ? Math.min(dist2D / maxR, 1.0) : 0;

            // Noise sampling with upward scroll + lean offset
            // Lean increases with height — base stays anchored, tip sways
            const leanFactor = ht * ht;  // quadratic: mostly affects upper flame
            const worldX = lx * 0.5 + leanX * leanFactor;
            const worldY = ly * 0.4 - time * p.scrollSpeed;
            const worldZ = lz * 0.5 + leanZ * leanFactor;

            const n = fbm(
              worldX * p.noiseFreq,
              worldY * p.noiseFreq,
              worldZ * p.noiseFreq,
              3
            );

            // Density: higher near center, lower at edges, noise perturbs
            const baseDensity = 1.0 - radialT * 0.7 - ht * 0.3;
            const density = baseDensity + n * p.noiseAmp;

            // Flicker: fast noise for shimmer
            const flick = valueNoise3D(
              lx * 2.0 + time * p.flickerSpeed,
              ly * 1.5 + time * p.flickerSpeed * 0.7,
              lz * 2.0
            ) * 0.25;

            // Threshold with billow modulation
            // Billow also increases with height — surges are more visible at the top
            const effectiveThreshold = p.densityThreshold + billowOffset * (0.3 + ht * 0.7);
            if (density + flick < effectiveThreshold) continue;

            // World position (grid-snapped)
            const wx = lx * gs;
            const wy = baseY + ly * gs;
            const wz = lz * gs;

            dummy.position.set(wx, wy, wz);
            dummy.scale.set(gs * 0.92, gs * 0.92, gs * 0.92);
            dummy.rotation.set(0, 0, 0);
            dummy.updateMatrix();
            coreMesh.setMatrixAt(coreCount, dummy.matrix);

            // View-dependent color: fake transparency via fresnel
            // Dot voxel's radial dir with camera view dir in XZ plane
            let viewDot = 0;
            if (dist2D > 0.01) {
              const radNX = lx / dist2D;
              const radNZ = lz / dist2D;
              viewDot = Math.abs(radNX * camNX + radNZ * camNZ);
            } else {
              viewDot = 1.0;
            }

            // Two axes drive the color ramp:
            // 1. HEIGHT is primary — base is white-hot, tips are red (like pixel art)
            // 2. VIEW DEPTH is secondary — center of visible face is hotter than edges
            //
            // Height contribution: strong, drives the base→tip gradient
            // View contribution: subtler, creates the illusion of seeing a hot core

            // View depth: 1 at center of visible face, 0 at silhouette
            const viewDepth = viewDot * (1.0 - p.fresnelBlend) + (1.0 - radialT) * p.fresnelBlend;

            // Combined ramp: height is dominant, view depth shifts within each band
            // ht=0 base, ht=1 tip. viewDepth pushes toward hotter colors.
            const heightRamp = ht;
            const viewShift = (1.0 - viewDepth) * 0.25; // view adds up to 0.25 toward cooler
            const colorT = Math.min(Math.max(heightRamp + viewShift, 0), 1.0);

            let r, g, b;
            if (colorT < 0.15) {
              // White-hot core at base
              const u = colorT / 0.15;
              r = lerp(p.coreColor[0], p.midColor[0], u);
              g = lerp(p.coreColor[1], p.midColor[1], u);
              b = lerp(p.coreColor[2], p.midColor[2], u);
            } else if (colorT < 0.45) {
              // Bright yellow body — largest band, like pixel art
              const u = (colorT - 0.15) / 0.3;
              r = lerp(p.midColor[0], p.outerColor[0], u);
              g = lerp(p.midColor[1], p.outerColor[1], u);
              b = lerp(p.midColor[2], p.outerColor[2], u);
            } else if (colorT < 0.75) {
              // Orange transition
              const u = (colorT - 0.45) / 0.3;
              r = lerp(p.outerColor[0], p.tipColor[0], u);
              g = lerp(p.outerColor[1], p.tipColor[1], u);
              b = lerp(p.outerColor[2], p.tipColor[2], u);
            } else {
              // Red tips — dark, fading out
              const u = (colorT - 0.75) / 0.25;
              r = lerp(p.tipColor[0], p.tipColor[0] * 0.3, u);
              g = lerp(p.tipColor[1], p.tipColor[1] * 0.2, u);
              b = lerp(p.tipColor[2], 0, u);
            }

            // Brightness boost based on density
            const bright = 0.7 + (density - p.densityThreshold) * 1.5;
            coreColors.setXYZ(coreCount, r * bright, g * bright, b * bright);
            coreCount++;
          }
        }
      }
      coreMesh.count = coreCount;
      coreMesh.instanceMatrix.needsUpdate = true;
      coreColors.needsUpdate = true;

      // ==========================================
      // EMBER PARTICLES: grid-snapped spiral drifters
      // ==========================================
      spawnAcc += p.emberRate * dt;
      while (spawnAcc >= 1 && embers.length < p.maxEmbers) {
        spawnAcc -= 1;
        // Spawn across the full flame base width, not just the core
        const spawnAngle = Math.random() * Math.PI * 2;
        const flameBaseWorld = halfW * gs;
        const spawnR = (0.3 + Math.random() * 0.7) * flameBaseWorld;
        // Spawn from mid-flame to top, not just the tip
        const spawnHeight = (0.3 + Math.random() * 0.7) * (p.gridHeight - 1) * gs;
        embers.push({
          x: Math.cos(spawnAngle) * spawnR,
          y: baseY + spawnHeight,
          z: Math.sin(spawnAngle) * spawnR,
          angle: spawnAngle,
          radius: spawnR,
          angularVel: (0.6 + Math.random() * 0.8) * (Math.random() < 0.5 ? 1 : -1) * p.emberSpiralSpeed,
          age: 0,
          maxAge: p.emberLifetime[0] + Math.random() * (p.emberLifetime[1] - p.emberLifetime[0]),
          seed: Math.random() * 100,
        });
      }
      if (spawnAcc >= 1) spawnAcc = 0;

      for (let i = embers.length - 1; i >= 0; i--) {
        const em = embers[i];
        em.age += dt;
        if (em.age >= em.maxAge) { embers.splice(i, 1); continue; }

        const t = em.age / em.maxAge;

        // Upward drift
        em.y += p.emberDrift * dt;

        // Spiral: rotate around flame axis, radius drifts outward
        em.angle += em.angularVel * dt;
        em.radius += 0.15 * dt; // gentle outward drift

        // Noise perturbation on top of spiral
        const nx = fbm(em.seed, em.y * 2 + time * 1.5, 0, 2);
        const nz = fbm(em.seed + 50, em.y * 2 + time * 1.5 + 50, 0, 2);
        
        em.x = Math.cos(em.angle) * em.radius + nx * p.emberNoiseAmp * 0.3;
        em.z = Math.sin(em.angle) * em.radius + nz * p.emberNoiseAmp * 0.3;
      }

      let emberCount = 0;
      for (let i = 0; i < embers.length && emberCount < maxEmbers; i++) {
        const em = embers[i];
        const t = em.age / em.maxAge;

        // Grid-snap position
        const sx = Math.round(em.x / gs) * gs;
        const sy = Math.round(em.y / gs) * gs;
        const sz = Math.round(em.z / gs) * gs;

        const size = gs * 0.92 * (1.0 - t * 0.6);
        dummy.position.set(sx, sy, sz);
        dummy.scale.set(size, size, size);
        dummy.rotation.set(0, 0, 0);
        dummy.updateMatrix();
        emberMesh.setMatrixAt(emberCount, dummy.matrix);

        // Ember color: starts as outer flame color, fades to dark
        const fade = 1.0 - t;
        emberColors.setXYZ(emberCount,
          p.emberColor[0] * fade * 0.8,
          p.emberColor[1] * fade * 0.8,
          p.emberColor[2] * fade * 0.6
        );
        emberCount++;
      }
      emberMesh.count = emberCount;
      emberMesh.instanceMatrix.needsUpdate = true;
      emberColors.needsUpdate = true;

      // ==========================================
      // POINT LIGHT: flicker for environment
      // ==========================================
      const flick = 1.0
        + Math.sin(time * 11) * p.flickerIntensity * 0.5
        + Math.sin(time * 7.7) * p.flickerIntensity * 0.3
        + fbm(time * 5, 0, 0, 2) * p.flickerIntensity;
      fireLight.intensity = p.lightIntensity * flick;
      fireLight.distance = p.lightRadius;
      fireLight.color.setRGB(p.lightColor[0], p.lightColor[1], p.lightColor[2]);

      renderer.render(scene, camera);
    }

    animate();
    return () => {
      cancelAnimationFrame(frameRef.current);
      window.removeEventListener("resize", resize);
      renderer.dispose();
    };
  }, []);

  // Keep autoRotate ref in sync
  const autoRotateRef = useRef(autoRotate);
  useEffect(() => { autoRotateRef.current = autoRotate; }, [autoRotate]);

  const exportJSON = () => {
    const p = params;
    return JSON.stringify({
      grid: { cell_size: p.gridSize, width: p.gridWidth, depth: p.gridDepth, height: p.gridHeight },
      shape: { base_radius: p.baseRadius, taper_power: p.taperPower, density_threshold: p.densityThreshold, fresnel_blend: p.fresnelBlend },
      noise: { frequency: p.noiseFreq, amplitude: p.noiseAmp, scroll_speed: p.scrollSpeed, flicker_speed: p.flickerSpeed },
      billow: { frequency: p.billowFreq, depth: p.billowDepth, sharpness: p.billowSharpness },
      lean: { rotation_speed: p.leanSpeed, amount: p.leanAmount },
      color_ramp: [
        { t: 0.0, label: "core", rgb: p.coreColor },
        { t: 0.15, label: "mid", rgb: p.midColor },
        { t: 0.45, label: "outer", rgb: p.outerColor },
        { t: 0.75, label: "tip", rgb: p.tipColor },
      ],
      embers: { rate: p.emberRate, max: p.maxEmbers, lifetime: p.emberLifetime, drift: p.emberDrift },
      light: { intensity: p.lightIntensity, radius: p.lightRadius, flicker: p.flickerIntensity, color: p.lightColor },
    }, null, 2);
  };

  const panel = {
    position: "absolute", right: 0, top: 0, bottom: 0, width: 250,
    background: "rgba(10, 12, 18, 0.93)", borderLeft: "1px solid rgba(232,168,72,0.12)",
    padding: "12px 14px", overflowY: "auto", zIndex: 10, backdropFilter: "blur(8px)",
  };
  const secLabel = {
    fontSize: 9, fontFamily: "monospace", color: "#4a5060", textTransform: "uppercase",
    letterSpacing: "0.12em", marginTop: 12, marginBottom: 6,
    borderBottom: "1px solid rgba(232,168,72,0.06)", paddingBottom: 3,
  };
  const btnStyle = (active, color = "#e8a848") => ({
    flex: 1, padding: "4px 0", fontSize: 9, fontFamily: "monospace", borderRadius: 3, cursor: "pointer",
    background: active ? `rgba(${color === "#e8a848" ? "232,168,72" : "100,200,255"},0.12)` : "rgba(255,255,255,0.04)",
    border: `1px solid ${active ? `rgba(${color === "#e8a848" ? "232,168,72" : "100,200,255"},0.25)` : "rgba(255,255,255,0.08)"}`,
    color: active ? color : "#5a6270",
  });

  return (
    <div style={{ width: "100%", height: "100vh", position: "relative", background: "#08090d", fontFamily: "system-ui, sans-serif" }}>
      <div style={{ position: "absolute", top: 0, left: 0, right: 250, bottom: 0 }}>
        <canvas ref={canvasRef} style={{ width: "100%", height: "100%", display: "block" }} />
      </div>

      <div style={{
        position: "absolute", top: 0, left: 0, right: 250, padding: "10px 16px", zIndex: 10,
        background: "linear-gradient(180deg, rgba(8,9,13,0.85) 0%, transparent 100%)",
      }}>
        <div style={{ fontSize: 12, fontFamily: "monospace", color: "#e8a848", letterSpacing: "0.06em" }}>
          VOXEL FIRE v2
        </div>
        <div style={{ fontSize: 9, color: "#3a4050", fontFamily: "monospace", marginTop: 1 }}>
          Grid-snapped flame core · self-emissive · layered color
        </div>
      </div>

      <div style={panel}>
        <div style={{ display: "flex", gap: 4, marginBottom: 8 }}>
          <button onClick={() => setAutoRotate(!autoRotate)} style={btnStyle(autoRotate)}>
            {autoRotate ? "ORBITING" : "STATIC"}
          </button>
          <button onClick={() => setShowExport(!showExport)} style={btnStyle(showExport, "#8ad")}>
            EXPORT
          </button>
          <button onClick={() => { setParams({...DEFAULT_PARAMS}); paramsRef.current = {...DEFAULT_PARAMS}; }} style={btnStyle(false)}>
            RESET
          </button>
        </div>

        {showExport && (
          <pre style={{
            fontSize: 8, color: "#8ad", background: "rgba(0,0,0,0.4)", padding: 8, borderRadius: 3,
            marginBottom: 8, maxHeight: 180, overflowY: "auto", whiteSpace: "pre-wrap",
            border: "1px solid rgba(100,200,255,0.12)", fontFamily: "monospace",
          }}>{exportJSON()}</pre>
        )}

        <div style={secLabel}>Grid</div>
        <Slider label="Cell Size" value={params.gridSize} min={0.04} max={0.18} step={0.01} onChange={v => updateParam("gridSize", v)} />
        <Slider label="Width" value={params.gridWidth} min={3} max={11} step={2} onChange={v => updateParam("gridWidth", v)} />
        <Slider label="Depth" value={params.gridDepth} min={3} max={11} step={2} onChange={v => updateParam("gridDepth", v)} />
        <Slider label="Height" value={params.gridHeight} min={6} max={24} step={1} onChange={v => updateParam("gridHeight", v)} />

        <div style={secLabel}>Shape</div>
        <Slider label="Base Radius" value={params.baseRadius} min={1.0} max={4.5} step={0.1} onChange={v => updateParam("baseRadius", v)} />
        <Slider label="Taper" value={params.taperPower} min={0.5} max={3.0} step={0.1} onChange={v => updateParam("taperPower", v)} />
        <Slider label="Density Cutoff" value={params.densityThreshold} min={0.1} max={0.7} step={0.02} onChange={v => updateParam("densityThreshold", v)} />
        <Slider label="Fresnel Blend" value={params.fresnelBlend} min={0} max={1.0} step={0.05} onChange={v => updateParam("fresnelBlend", v)} />

        <div style={secLabel}>Noise</div>
        <Slider label="Frequency" value={params.noiseFreq} min={0.5} max={5.0} step={0.1} onChange={v => updateParam("noiseFreq", v)} />
        <Slider label="Amplitude" value={params.noiseAmp} min={0.1} max={1.5} step={0.05} onChange={v => updateParam("noiseAmp", v)} />
        <Slider label="Scroll Speed" value={params.scrollSpeed} min={0.5} max={6.0} step={0.1} onChange={v => updateParam("scrollSpeed", v)} />
        <Slider label="Flicker Speed" value={params.flickerSpeed} min={0.5} max={8.0} step={0.1} onChange={v => updateParam("flickerSpeed", v)} />

        <div style={secLabel}>Billow</div>
        <Slider label="Frequency" value={params.billowFreq} min={0.1} max={2.0} step={0.05} onChange={v => updateParam("billowFreq", v)} unit="Hz" />
        <Slider label="Depth" value={params.billowDepth} min={0} max={0.4} step={0.01} onChange={v => updateParam("billowDepth", v)} />
        <Slider label="Sharpness" value={params.billowSharpness} min={0.3} max={3.0} step={0.1} onChange={v => updateParam("billowSharpness", v)} />

        <div style={secLabel}>Lean</div>
        <Slider label="Rotation Speed" value={params.leanSpeed} min={0} max={0.5} step={0.01} onChange={v => updateParam("leanSpeed", v)} />
        <Slider label="Amount" value={params.leanAmount} min={0} max={2.5} step={0.1} onChange={v => updateParam("leanAmount", v)} />

        <div style={secLabel}>Embers</div>
        <Slider label="Rate" value={params.emberRate} min={0} max={15} step={1} onChange={v => updateParam("emberRate", v)} unit="/s" />
        <Slider label="Max" value={params.maxEmbers} min={5} max={80} step={5} onChange={v => updateParam("maxEmbers", v)} />
        <Slider label="Drift Speed" value={params.emberDrift} min={0.5} max={5.0} step={0.1} onChange={v => updateParam("emberDrift", v)} />
        <Slider label="Spiral Speed" value={params.emberSpiralSpeed} min={0} max={8.0} step={0.1} onChange={v => updateParam("emberSpiralSpeed", v)} />

        <div style={secLabel}>Environment Light</div>
        <Slider label="Intensity" value={params.lightIntensity} min={0} max={5.0} step={0.1} onChange={v => updateParam("lightIntensity", v)} />
        <Slider label="Radius" value={params.lightRadius} min={1} max={10} step={0.5} onChange={v => updateParam("lightRadius", v)} />
        <Slider label="Flicker" value={params.flickerIntensity} min={0} max={0.5} step={0.01} onChange={v => updateParam("flickerIntensity", v)} />

        <div style={{
          marginTop: 14, padding: "6px 8px", borderRadius: 3,
          background: "rgba(255,255,255,0.02)", border: "1px solid rgba(255,255,255,0.05)",
        }}>
          <div style={{ fontSize: 8, color: "#333a48", fontFamily: "monospace", lineHeight: 1.6 }}>
            Core voxels: up to {params.gridWidth * params.gridDepth * params.gridHeight}<br />
            Embers: up to {params.maxEmbers}<br />
            Draw calls: 2 (core + embers)<br />
            Material: MeshBasicMaterial (self-lit)<br />
            At 30 torches: ~{params.gridWidth * params.gridDepth * params.gridHeight * 30} eval, fewer drawn
          </div>
        </div>
      </div>
    </div>
  );
}
