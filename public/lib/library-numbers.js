// Each library kind has its own number pool in each space. IDs stay stable for stored references.
export const LIBRARY_SECTIONS = ['looks', 'overlays', 'effects'];
export const libraryNumberOk = n => Number.isFinite(n) && n > 0 && n <= Number.MAX_SAFE_INTEGER;
export function libraryNumberText(number) {
  const [digits, exponent] = String(number).split('e-');
  return exponent ? `0.${'0'.repeat(+exponent - 1)}${digits.replace('.', '')}` : digits;
}

function firstFree(used) {
  let number = 1;
  while (used.has(number)) number++;
  return number;
}

export function nextLibraryNumber(section, space) {
  return firstFree(new Set(Object.values(section || {}).filter(o => o?.space === space).map(o => o.number)));
}

export function fillLibraryNumbers(doc) {
  for (const section of LIBRARY_SECTIONS) {
    const pools = new Map(), missing = [];
    for (const [id, o] of Object.entries(doc[section] || {})) {
      if (id.startsWith('_') || !o || typeof o !== 'object' || Array.isArray(o)) continue;
      if (!pools.has(o.space)) pools.set(o.space, new Set());
      const used = pools.get(o.space);
      if (o.number == null) missing.push({ id, o, used });
      else if (libraryNumberOk(o.number)) used.add(o.number);
    }
    // Older shows could call a numeric object ID directly. Keep that number where it has not been reserved.
    for (const { id, o, used } of missing) if (/^\d+(?:\.\d+)?$/.test(id) && libraryNumberOk(+id) && !used.has(+id)) {
      o.number = +id;
      used.add(o.number);
    }
    for (const { o, used } of missing) if (o.number == null) {
      o.number = firstFree(used);
      used.add(o.number);
    }
  }
}
