/** @param {string | null | undefined} value */
export function executableName(value) { return value?.split(/[\\/]/).at(-1) || ''; }
/** @param {string | null | undefined} value */
export function isBuiltInCommunications(value) { return executableName(value).toLowerCase() === 'discord.exe'; }
/** @param {string | null | undefined} value */
export function canMarkCommunications(value) {
  const name = executableName(value);
  return !isBuiltInCommunications(name) && name.length > 4 && new TextEncoder().encode(name).length <= 255 && /\.exe$/i.test(name) && name.trim() === name && !/[\x00-\x1f\x7f:*?"<>|]/.test(name);
}
/** @param {string | null | undefined} value @param {string[]} selected */
export function isCommunicationsApp(value, selected) {
  const name = executableName(value).toLowerCase();
  return !!name && (isBuiltInCommunications(name) || selected.some(item => executableName(item).toLowerCase() === name));
}
/** @param {string[]} selected @param {string | null | undefined} value @param {boolean} marked */
export function updateCommunications(selected, value, marked) {
  const name = executableName(value);
  if (!name || isBuiltInCommunications(name)) return [...selected];
  const remaining = selected.filter(item => executableName(item).toLowerCase() !== name.toLowerCase());
  return marked ? [...remaining, name] : remaining;
}

/** @param {(value: string[]) => void} emit @param {{load: () => string[], save: (value: string[]) => void}} [storage] */
export function createCommunicationsMock(emit, storage = { load: () => [], save: () => {} }) {
  let selected = [...storage.load()];
  return {
    /** @param {string} command @param {{executables: string[]}} [args] */
    async invoke(command, args) {
      if (command === 'stream_safe_communications_get') return [...selected];
      if (command === 'stream_safe_communications_set' && args) {
        selected = [...args.executables];
        storage.save([...selected]);
        emit([...selected]);
        return [...selected];
      }
      throw new Error('Unknown communications command');
    },
  };
}
