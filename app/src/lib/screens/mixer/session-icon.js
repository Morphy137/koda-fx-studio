/** @param {number[] | null | undefined} bytes */
export function pngDataUrl(bytes) {
  const signature = [137, 80, 78, 71, 13, 10, 26, 10];
  if (!Array.isArray(bytes) || bytes.length < signature.length ||
      !signature.every((value, index) => bytes[index] === value) ||
      !bytes.every(value => Number.isInteger(value) && value >= 0 && value <= 255)) return null;
  let binary = '';
  for (let i = 0; i < bytes.length; i += 8192) binary += String.fromCharCode(...bytes.slice(i, i + 8192));
  return `data:image/png;base64,${btoa(binary)}`;
}

/** @param {{display_name?: string | null, executable?: string | null}} session @param {string} fallback */
export function sessionName(session, fallback) {
  return session.display_name?.trim() || session.executable?.trim().split(/[\\/]/).pop() || fallback;
}
