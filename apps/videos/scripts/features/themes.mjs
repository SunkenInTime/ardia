function stop(hue, saturation, lightness) {
  const radians = hue * Math.PI / 180;
  const x = 0.5 + 0.5 * saturation * Math.cos(radians);
  const y = 0.5 + 0.5 * saturation * Math.sin(radians);
  const amplitude = saturation * Math.min(lightness, 1 - lightness);
  const channel = offset => {
    const k = (offset + hue / 30) % 12;
    return lightness - amplitude * Math.max(-1, Math.min(k - 3, 9 - k, 1));
  };
  return { x, y, color: { r: channel(0), g: channel(8), b: channel(4), a: 1 } };
}

export const plumDusk = {
  mode: "dark", angle: 156, intensity: 0.48, grain: 1, texture: "grain", translucency: 0.72,
  stops: [stop(331, 0.8, 0.42), stop(33, 0.88, 0.48), stop(266, 0.76, 0.27)],
};

export const nordicAurora = {
  mode: "dark", angle: 338, intensity: 0.66, grain: 0.85, texture: "denim", translucency: 0.48,
  stops: [stop(230, 0.85, 0.46), stop(171, 0.87, 0.32), stop(267, 0.86, 0.42)],
};

export const pineMoss = {
  mode: "dark", angle: 112, intensity: 0.36, grain: 0.98, texture: "sand", translucency: 0.55,
  stops: [stop(160, 0.94, 0.22), stop(99, 0.48, 0.4), stop(49, 0.85, 0.34)],
};

export const oceanSlate = {
  mode: "dark", angle: 184, intensity: 0.6, grain: 0.92, texture: "tweed", translucency: 0.35,
  stops: [stop(216, 0.89, 0.24), stop(190, 0.94, 0.4), stop(246, 0.74, 0.37)],
};

export const emberVelvet = {
  mode: "dark", angle: 25, intensity: 0.78, grain: 0.72, texture: "grain", translucency: 0.62,
  stops: [stop(345, 0.82, 0.36), stop(16, 0.81, 0.5), stop(284, 0.58, 0.28)],
};

export const copperNight = {
  mode: "dark", angle: 151, intensity: 0.28, grain: 0.45, texture: "sand", translucency: 1,
  stops: [stop(31, 0.93, 0.56), stop(14, 0.34, 0.22)],
};

export const midnightFig = {
  mode: "dark", angle: 212, intensity: 0.54, grain: 0.68, texture: "denim", translucency: 0.8,
  stops: [stop(279, 0.72, 0.31), stop(317, 0.62, 0.46), stop(239, 0.71, 0.24)],
};

export const glacierInk = {
  mode: "dark", angle: 72, intensity: 0.22, grain: 0.56, texture: "grain", translucency: 0.92,
  stops: [stop(198, 0.58, 0.64), stop(224, 0.85, 0.15)],
};

export const mossOchre = {
  mode: "dark", angle: 294, intensity: 0.42, grain: 0.88, texture: "tweed", translucency: 0.67,
  stops: [stop(82, 0.51, 0.28), stop(41, 0.93, 0.51), stop(19, 0.78, 0.29)],
};

export const indigoVelvet = {
  mode: "dark", angle: 84, intensity: 0.82, grain: 0.77, texture: "sand", translucency: 0.3,
  stops: [stop(254, 0.88, 0.42), stop(217, 0.91, 0.34)],
};

export const apricotMist = {
  mode: "light", angle: 135, intensity: 0.32, grain: 0.5, texture: "grain", translucency: 0.7,
  stops: [stop(24, 0.87, 0.79), stop(346, 0.55, 0.86)],
};
