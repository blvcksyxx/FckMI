/** @typedef {{ index: number, name: string, start_sector: number, size_bytes: number }} Partition */

/** @param {Partition[]} partitions @param {string} query @returns {Partition[]} */
export function filterPartitions(partitions, query) {
  const normalizedQuery = query.trim().toLocaleLowerCase();
  if (!normalizedQuery) return partitions;
  return partitions.filter((partition) =>
    `${partition.index} ${partition.name} ${partition.start_sector} ${partition.size_bytes}`
      .toLocaleLowerCase()
      .includes(normalizedQuery),
  );
}

/** @param {Partition[]} partitions @param {{ serial: string, storage: string, lun: number }} device */
export function exportPartitionCsv(partitions, device) {
  const quote = (value) => `"${String(value).replaceAll('"', '""')}"`;
  const rows = [
    ['device_serial', 'storage', 'lun', 'index', 'name', 'start_sector', 'size_bytes'],
    ...partitions.map((partition) => [
      device.serial,
      device.storage,
      device.lun,
      partition.index,
      partition.name,
      partition.start_sector,
      partition.size_bytes,
    ]),
  ];
  return `\uFEFF${rows.map((row) => row.map(quote).join(',')).join('\r\n')}\r\n`;
}
