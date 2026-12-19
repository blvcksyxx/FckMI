import test from 'node:test';
import assert from 'node:assert/strict';
import { fastbootPlanAllowed, fastbootReviewAllowed, firmwareDownloadEnabled, profileAllows } from '../src/lib/flash-plan.js';

const plan = {
  expected_codename: 'alias-mido',
  operation: 'fastboot.flash_rom',
  dry_run: true,
  actions: [{ kind: 'flash', partition: 'boot' }]
};

test('preparing a ROM FlashPlan does not grant its writes', () => {
  const profile = { codename: 'mido', codename_aliases: ['alias-mido'], allowed_operations: [], allowed_partitions: [] };
  assert.equal(profileAllows([profile], 'alias-mido', 'fastboot.flash_rom'), false);
  assert.equal(fastbootPlanAllowed(plan, [profile]), false);
  assert.equal(fastbootReviewAllowed({ plan, rom_preflight: { blockers: [] } }, [profile]), false);
});

test('write review requires both an operation grant and a partition grant', () => {
  const profile = {
    codename: 'mido',
    codename_aliases: ['alias-mido'],
    allowed_operations: ['fastboot.flash_rom'],
    allowed_partitions: []
  };
  assert.equal(fastbootPlanAllowed(plan, [profile]), false);
  profile.allowed_partitions = ['Boot'];
  assert.equal(fastbootPlanAllowed(plan, [profile]), true);
  assert.equal(fastbootReviewAllowed({ plan, rom_preflight: { blockers: [] } }, [profile]), true);
  assert.equal(fastbootReviewAllowed({ plan, rom_preflight: { blockers: ['unknown AVB'] } }, [profile]), false);
});

test('ROM authenticity and AVB preflight blockers prevent the GUI from enabling writes', () => {
  const profile = {
    codename: 'mido',
    codename_aliases: ['alias-mido'],
    allowed_operations: ['fastboot.flash_rom'],
    allowed_partitions: ['boot']
  };
  const blockers = [
    'ROM package authenticity is not verified against a trusted signed catalog digest',
    'AVB support is unknown for this device profile'
  ];
  assert.equal(fastbootPlanAllowed(plan, [profile]), true);
  assert.equal(fastbootReviewAllowed({ plan, rom_preflight: { blockers } }, [profile]), false);
});

test('firmware downloads require an exact trusted SHA-256 from the signed catalog', () => {
  assert.equal(firmwareDownloadEnabled({ sha256: 'a'.repeat(64) }), true);
  assert.equal(firmwareDownloadEnabled({ sha256: 'a'.repeat(63) }), false);
  assert.equal(firmwareDownloadEnabled({ sha256: 'not a digest' }), false);
  assert.equal(firmwareDownloadEnabled({}), false);
  assert.equal(firmwareDownloadEnabled(undefined), false);
});

test('plans fail closed for unknown profiles, empty actions and executable submissions', () => {
  const profile = { codename: 'mido', allowed_operations: ['fastboot.flash_rom'], allowed_partitions: ['boot'] };
  assert.equal(fastbootPlanAllowed(plan, []), false);
  assert.equal(fastbootPlanAllowed({ ...plan, actions: [] }, [profile]), false);
  assert.equal(fastbootPlanAllowed({ ...plan, dry_run: false }, [profile]), false);
  assert.equal(fastbootPlanAllowed({ ...plan, actions: [{ kind: 'shell', partition: 'boot' }] }, [profile]), false);
});
