import test from 'node:test';
import assert from 'node:assert/strict';
import { exportPartitionCsv, filterPartitions } from '../src/lib/partitions.js';

const partitions = [
  { index: 21, name: 'boot', start_sector: 131072, size_bytes: 67108864 },
  { index: 24, name: 'system', start_sector: 262144, size_bytes: 3221225472 },
];

test('partition filtering matches names and numeric GPT fields', () => {
  assert.deepEqual(filterPartitions(partitions, ' BOOT '), [partitions[0]]);
  assert.deepEqual(filterPartitions(partitions, '3221225472'), [partitions[1]]);
  assert.deepEqual(filterPartitions(partitions, 'missing'), []);
});

test('partition CSV includes device and storage identity and escapes names', () => {
  const csv = exportPartitionCsv(
    [{ ...partitions[0], name: 'boot, "slot"' }],
    { serial: 'EDL-01', storage: 'emmc', lun: 0 },
  );
  assert.match(csv, /^\uFEFF"device_serial","storage","lun"/);
  assert.match(csv, /"EDL-01","emmc","0","21","boot, ""slot""","131072","67108864"/);
});
