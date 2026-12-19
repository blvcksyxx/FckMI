<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open } from '@tauri-apps/plugin-dialog';
  import { filterFirmwareForDevice } from './lib/catalog.js';
  import { filterDeviceProfiles } from './lib/compatibility.js';
  import { fastbootPlanAllowed as isFastbootPlanAllowed, fastbootReviewAllowed as isFastbootReviewAllowed, firmwareDownloadEnabled, profileAllows as deviceProfileAllows } from './lib/flash-plan.js';
  import { exportPartitionCsv, filterPartitions } from './lib/partitions.js';
  import { Activity, Archive, ArrowDownToLine, BookOpen, Cable, Check, ChevronDown, CircleHelp, Code2, Database, Download, FileArchive, Languages, LayoutDashboard, List, LockKeyhole, RotateCcw, Search, Settings, ShieldCheck, Smartphone, Terminal, TriangleAlert, Usb, X } from '@lucide/svelte';
  import bundledFirmware from './data/catalog.json';
  import bundledDevices from './data/devices.json';

  type DeviceProfile = { codename: string; codename_aliases?: string[]; allowed_operations: string[]; allowed_partitions: string[]; marketing_names: string[]; model_numbers: string[]; regions: string[]; soc: string; storage: string; partition_scheme: string; dynamic_partitions: string; fastbootd: string; ab_slots: string; anti_rollback: string; avb: string; support_status: string; verified_operations: string[]; rom_metadata_status: string; firmware_catalog: { official_roms: Array<{ name: string; url: string; source_kind: string; source_url?: string | null; version?: string; checksum?: string | null; region?: string | null }>; custom_roms: Array<{ name: string; url: string; source_kind: string; source_url?: string | null; version?: string; checksum?: string | null; region?: string | null }> }; external?: boolean; source: { model_identity: string; soc_and_storage: string; chipset_note: string } };
  type Device = { serial: string; manufacturer?: string; model?: string; codename?: string; soc?: string; mode: string; bootloader_unlocked?: boolean };
  type FastbootPartitionFacts = { name: string; sizeBytes?: number | null; hasSlot?: boolean | null; isLogical?: boolean | null; partitionType?: string | null };
  type FastbootLayoutFacts = { product?: string | null; isUserspace?: boolean | null; currentSlot?: string | null; slotCount?: number | null; secure?: boolean | null; unlocked?: boolean | null; antiRollbackIndex?: number | null; partitions: FastbootPartitionFacts[] };
  type EdlDevice = { vendor_id: number; product_id: number; product?: string; serial?: string; qdl_serial?: string };
  type EdlPartition = { index: number; name: string; start_sector: number; size_bytes: number };
  type BackupEntry = { path: string; name: string; bytes: number };
  type FlashTarget = { transport: 'fastboot' | 'fastbootd' } | { transport: 'edl'; loader_path: string; storage: string; lun: number; start_sector: number };
  type FlashAction = { kind: 'flash' | 'erase' | 'wipe_userdata' | 'set_active_slot' | 'reboot'; argument?: string | null; target: FlashTarget; partition: string; image_path: string; image_size: number; expected_sha256: string; partition_size?: number };
  type FlashPlan = { device_serial: string; expected_codename: string; operation: string; actions: FlashAction[]; erases_user_data: boolean; dry_run: boolean };
  type RomPreflight = { romAuthenticityVerified: boolean; romRegion?: string | null; deviceRegion?: string | null; regionCompatible?: boolean | null; romAntiRollback?: number | null; deviceAntiRollback?: number | null; antiRollbackSafe?: boolean | null; avbImagePresent: boolean; deviceSecure?: boolean | null; slotCount?: number | null; layoutCompatible: boolean; blockers: string[] };
  type FlashReview = { plan: FlashPlan; device_model: string; image_sha256: string; rom_preflight?: RomPreflight | null; rom_script_path?: string | null };
  type EdlFlashReview = FlashReview;
  type Firmware = { codename: string; rom_name: string; version: string; android_version: string; release_date: string; file_name: string; download_url: string; source_url: string; file_size_bytes?: number; sha256?: string; signature: string; installation_method: string; gapps: string; maintainer: string; official: boolean; maintenance: string; known_issues: string[] };
  const localFirmware: Firmware = { codename: bundledFirmware.device_codename, rom_name: bundledFirmware.rom_name, version: bundledFirmware.rom_version, android_version: bundledFirmware.android_version, release_date: bundledFirmware.release_date, file_name: bundledFirmware.file_name, download_url: bundledFirmware.download_url, source_url: bundledFirmware.source_url, file_size_bytes: bundledFirmware.file_size_bytes ?? undefined, sha256: bundledFirmware.sha256 ?? undefined, signature: bundledFirmware.signature_availability, installation_method: bundledFirmware.installation_method, gapps: bundledFirmware.gapps_status, maintainer: bundledFirmware.maintainer, official: bundledFirmware.official, maintenance: bundledFirmware.maintenance_status, known_issues: bundledFirmware.known_issues };
  const pages = ['overview', 'devices', 'flash', 'firmware', 'partitions', 'backups', 'recovery', 'logs', 'settings', 'about'];
  const icons = [LayoutDashboard, Smartphone, ArrowDownToLine, FileArchive, List, Archive, RotateCcw, Terminal, Settings, CircleHelp];
  let page = 'overview';
  let lang: 'en' | 'ru' = 'en';
  let expert = false;
  let devices: Device[] = [];
  let inspectedLayouts: Record<string, FastbootLayoutFacts> = {};
  let inspectingLayoutSerial = '';
  let layoutInspectionError = '';
  let deviceProfiles: DeviceProfile[] = bundledDevices.devices as DeviceProfile[];
  let deviceQuery = '';
  let fastbootSelectedSerial = '';
  let flashImagePath = '';
  let fastbootScriptPath = '';
  let flashPartition = 'boot';
  let flashReview: FlashReview | null = null;
  let confirmationSerial = '';
  let flashStatus = '';
  let flashProgress = '';
  let flashBusy = false;
  let edlDevices: EdlDevice[] = [];
  let edlSelectedSerial = '';
  let edlBackendAvailable = false;
  let edlBackendMessage = '';
  let edlLoaderPath = '';
  let edlStorage = 'emmc';
  let edlLun = 0;
  let edlPartition = '';
  let edlPartitions: EdlPartition[] = [];
  let partitionQuery = '';
  let edlOperation = '';
  let edlImagePath = '';
  let edlRawprogramPath = '';
  let edlFlashReview: EdlFlashReview | null = null;
  let edlConfirmationSerial = '';
  let edlConfirmedModel = false;
  let edlDeviceCodename = 'mido';
  let edlConfirmedCodename = '';
  function profileAllows(codename: string | undefined, operation: string) {
    return deviceProfileAllows(deviceProfiles, codename, operation);
  }
  function fastbootPlanAllowed(plan: FlashPlan) {
    return isFastbootPlanAllowed(plan, deviceProfiles);
  }
  function fastbootReviewAllowed(review: FlashReview) {
    return isFastbootReviewAllowed(review, deviceProfiles);
  }
  function localizedPreflightBlocker(message: string) {
    if (lang !== 'ru') return message;
    const fixed: Record<string, string> = {
      'Live Fastboot product does not match the selected device profile': 'Кодовое имя из Fastboot не совпадает с выбранным профилем устройства',
      'Bootloader is locked according to the live Fastboot layout': 'Fastboot сообщает, что загрузчик заблокирован',
      'ROM region does not match the device region': 'Регион ROM не совпадает с регионом устройства',
      'ROM or device region could not be determined': 'Не удалось определить регион ROM или устройства',
      'ROM Anti-Rollback index is lower than the live device index': 'Индекс Anti-Rollback ROM ниже индекса устройства',
      'Anti-Rollback compatibility could not be verified': 'Не удалось проверить совместимость Anti-Rollback',
      'ROM package authenticity is not verified against a trusted signed catalog digest': 'Подлинность ROM не подтверждена доверенным хешем подписанного каталога',
      'The profile says AVB is absent but the ROM contains vbmeta images': 'Профиль указывает отсутствие AVB, но в ROM есть образы vbmeta',
      'AVB metadata is present, but its chain, rollback indexes, and signing keys are not authenticated by FckMI': 'FckMI не проверяет цепочку AVB, индексы отката и ключи подписи',
      'The AVB-capable profile requires vbmeta images': 'Для профиля с AVB нужны образы vbmeta',
      'AVB support is unknown for this device profile': 'Поддержка AVB неизвестна для профиля устройства',
      'Slot layout is not confirmed by both profile and bootloader': 'Разметка слотов не подтверждена профилем и загрузчиком',
      'ROM script requires A/B slots, but the device reports fewer than two': 'Скрипту ROM нужны слоты A/B, но устройство сообщает меньше двух',
      'Live slot count conflicts with the device profile': 'Число слотов устройства противоречит профилю',
      'Partition scheme is not established by the profile': 'Схема разделов не подтверждена профилем'
    };
    if (fixed[message]) return fixed[message];
    let match = message.match(/^(.*) is logical and requires Fastbootd$/);
    if (match) return `Раздел ${match[1]} логический и требует Fastbootd`;
    match = message.match(/^Fastbootd is not confirmed for logical partition (.*)$/);
    if (match) return `Fastbootd не подтверждён для логического раздела ${match[1]}`;
    match = message.match(/^Dynamic-partition support is not confirmed for (.*)$/);
    if (match) return `Поддержка динамических разделов не подтверждена для ${match[1]}`;
    match = message.match(/^Live logical\/physical type is unknown for (.*)$/);
    if (match) return `Неизвестен текущий тип раздела (логический/физический): ${match[1]}`;
    match = message.match(/^(.*) is explicitly reported as an unslotted partition$/);
    if (match) return `Fastboot сообщает, что раздел ${match[1]} не имеет слота`;
    match = message.match(/^Slot status is unknown for (.*)$/);
    if (match) return `Неизвестно, слотный ли раздел ${match[1]}`;
    return message;
  }
  let backups: BackupEntry[] = [];
  let backupStatus = '';
  let verifyingBackup = '';
  let preparingRestore = '';
  let firmware: Firmware[] = [localFirmware];
  let firmwareDeviceCodename = '';
  let firmwareTargetManual = false;
  let recoveryGuide: Firmware | null = null;
  let recoveryDeviceConfirmed = false;
  let recoveryInstructionsConfirmed = false;
  let recoveryArchivePath = '';
  let recoveryArchiveSha256 = '';
  let recoveryArchiveStatus = '';
  let recoveryArchiveAcknowledged = false;
  let catalogBusy = false;
  let catalogStatus = '';
  let backendAvailable = false;
  let backendMessage = '';
  let discoveryBusy = false;
  let autoDiscovery = true;
  let downloadBusy = false;
  let activeDownload: Firmware | null = null;
  let downloadStatus = '';
  let query = '';
  let logs: string[] = [];
  let showSafety = false;
  let error = '';
  const copy = {
    en: { modeAdvancedInfo: 'Partitions, backups, and raw logs are available in Expert mode.', overview: 'Overview', devices: 'Devices', flash: 'Flash', firmware: 'Firmware', partitions: 'Partitions', backups: 'Backups', recovery: 'Recovery', logs: 'Logs', settings: 'Settings', about: 'About', subtitle: 'Xiaomi device service', connected: 'Connected devices', noDevice: 'No Fastboot device detected', connect: 'Connect a device in Fastboot mode to begin.', fastboot: 'Fastboot backend', unavailable: 'Unavailable', available: 'Available', official: 'Official Platform-Tools', refresh: 'Refresh devices', modeSimple: 'Simple', modeExpert: 'Expert', safeTitle: 'Safety by design', safeText: 'Every write requires a reviewed plan, validated device identity, and a separate owner confirmation.', catalog: 'Firmware catalog', source: 'Upstream source', install: 'Recovery installation', unknownHash: 'Upstream SHA-256 not listed', archived: 'Archived release', learn: 'Open installation source', download: 'Download upstream', downloading: 'Downloading', downloadNeedsDesktop: 'Run the desktop app to download firmware.', importLocal: 'Import local firmware', imported: 'Imported', selectLoader: 'Select authorized programmer', readGpt: 'Read GPT', backupPartition: 'Back up partition', partitionName: 'Partition name', chooseEdl: 'Connect one Qualcomm EDL 9008 device and select its compatible programmer.', edlIdentity: 'USB identity does not identify the phone model. EDL writes require explicit model and serial confirmation.', noResults: 'No matching firmware', emptyLogs: 'Backend messages will appear here when you refresh device discovery.', coming: 'This workflow is not available yet.', comingText: 'FckMI does not report this operation as supported until its backend is implemented and validated.', unsupported: 'Not implemented', select: 'Select a workflow from the sidebar.', profileOnly: 'Profile is a hint only; device identity must be verified from Fastboot.', simpleStep: 'Connect your device', simpleBody: 'Power off the phone, then hold Volume Down + Power to enter Fastboot. Connect it by USB.', hardware: 'Read-only device checks only; no partition writes have been tested.', languages: 'Language', version: 'Version 0.1.0', codename: 'Codename', model: 'Model', serial: 'Serial', state: 'State', retry: 'Retry', local: 'Local catalog' },
    ru: { modeAdvancedInfo: 'Разделы, резервные копии и журнал доступны в экспертном режиме.', overview: 'Обзор', devices: 'Устройства', flash: 'Прошивка', firmware: 'Прошивки', partitions: 'Разделы', backups: 'Резервные копии', recovery: 'Восстановление', logs: 'Журнал', settings: 'Настройки', about: 'О программе', subtitle: 'Обслуживание Xiaomi', connected: 'Подключённые устройства', noDevice: 'Fastboot-устройство не обнаружено', connect: 'Подключите устройство в режиме Fastboot.', fastboot: 'Движок Fastboot', unavailable: 'Недоступен', available: 'Доступен', official: 'Официальный Platform-Tools', refresh: 'Обновить устройства', modeSimple: 'Простой', modeExpert: 'Эксперт', safeTitle: 'Безопасность по умолчанию', safeText: 'Каждая запись требует проверенного плана, подтверждённой модели и отдельного согласия владельца.', catalog: 'Каталог прошивок', source: 'Источник проекта', install: 'Установка через recovery', unknownHash: 'SHA-256 не опубликован источником', archived: 'Архивная сборка', learn: 'Инструкция проекта', download: 'Скачать с источника', downloading: 'Загрузка', downloadNeedsDesktop: 'Для загрузки используйте desktop-приложение.', importLocal: 'Импортировать локальную прошивку', imported: 'Импортировано', selectLoader: 'Выбрать авторизованный программатор', readGpt: 'Прочитать GPT', backupPartition: 'Сохранить раздел', partitionName: 'Имя раздела', chooseEdl: 'Подключите одно устройство Qualcomm EDL 9008 и выберите совместимый программатор.', edlIdentity: 'USB-идентификатор не определяет модель телефона. Для записи EDL нужны явные подтверждения модели и serial.', noResults: 'Прошивки не найдены', emptyLogs: 'Сообщения backend появятся здесь после проверки устройств.', coming: 'Этот сценарий пока недоступен.', comingText: 'FckMI не заявляет поддержку операции, пока backend не реализован и не проверен.', unsupported: 'Не реализовано', select: 'Выберите раздел в боковом меню.', profileOnly: 'Профиль — только подсказка; модель необходимо проверить через Fastboot.', simpleStep: 'Подключите устройство', simpleBody: 'Выключите телефон, затем удерживайте Громкость вниз + Питание для входа в Fastboot. Подключите USB.', hardware: 'Проверены только операции чтения; запись разделов не тестировалась.', languages: 'Язык', version: 'Версия 0.1.0', codename: 'Кодовое имя', model: 'Модель', serial: 'Серийный номер', state: 'Состояние', retry: 'Повторить', local: 'Локальный каталог' }
  };
  $: t = copy[lang];
  $: filteredFirmware = filterFirmwareForDevice(firmware, firmwareDeviceCodename, query);
  $: filteredDeviceProfiles = filterDeviceProfiles(deviceProfiles, deviceQuery);
  $: filteredPartitions = filterPartitions(edlPartitions, partitionQuery);
  $: recoveryArchiveAccepted = Boolean(recoveryArchiveSha256) && (recoveryGuide?.sha256
    ? recoveryArchiveSha256.toLowerCase() === recoveryGuide.sha256.toLowerCase()
    : recoveryArchiveAcknowledged);
  const flashCopy = {
    en: { selectDevice: 'Select Fastboot device', selectImage: 'Choose .img file', partition: 'Target partition', prepare: 'Prepare dry-run', confirmTitle: 'Review Fastboot write', execute: 'Write reviewed image', cancel: 'Cancel review', typeSerial: 'Type the exact device serial', warning: 'The SHA-256 protects against file changes; it does not prove the image is compatible. Flash only an image verified for mido and this partition.', unlock: 'The bootloader must be confirmed unlocked.', allowed: 'Only boot, recovery, system and vendor are enabled in this review flow.' },
    ru: { selectDevice: 'Выберите Fastboot-устройство', selectImage: 'Выбрать файл .img', partition: 'Целевой раздел', prepare: 'Проверить план (dry-run)', confirmTitle: 'Проверка записи Fastboot', execute: 'Записать проверенный образ', cancel: 'Отменить проверку', typeSerial: 'Введите точный серийный номер устройства', warning: 'SHA-256 защищает файл от подмены после проверки, но не подтверждает совместимость. Используйте образ, проверенный для mido и этого раздела.', unlock: 'Загрузчик должен быть подтверждён как разблокированный.', allowed: 'В этом сценарии доступны только boot, recovery, system и vendor.' }
  };
  $: fl = flashCopy[lang];

  async function refreshDevices(quiet = false) {
    error = '';
    if (!isTauri()) { backendAvailable = false; backendMessage = 'Run the desktop app to access the Fastboot backend.'; logs = [...logs, '[info] Browser preview: device discovery requires the desktop backend.']; return; }
    if (discoveryBusy) return;
    discoveryBusy = true;
    try {
      const previousSnapshot = JSON.stringify({ devices, edlDevices });
      const [result, edl] = await Promise.all([
        invoke<{ devices: Device[]; backend_available: boolean; message?: string }>('detect_fastboot_devices'),
        invoke<{ devices: EdlDevice[]; backend_available: boolean; message?: string }>('detect_edl_devices')
      ]);
      devices = result.devices; backendAvailable = result.backend_available; backendMessage = result.message ?? '';
      if (!firmwareTargetManual && devices.length === 1 && devices[0].codename) firmwareDeviceCodename = devices[0].codename;
      if (!devices.some((device) => device.serial === fastbootSelectedSerial)) fastbootSelectedSerial = devices.length === 1 ? devices[0].serial : '';
      edlDevices = edl.devices; edlBackendAvailable = edl.backend_available; edlBackendMessage = edl.message ?? '';
      if (!edlDevices.some((device) => device.qdl_serial === edlSelectedSerial)) edlSelectedSerial = edlDevices.length === 1 ? (edlDevices[0].qdl_serial ?? '') : '';
      if (!quiet || previousSnapshot !== JSON.stringify({ devices, edlDevices })) {
        logs = [...logs, `[info] Fastboot discovery completed: ${devices.length} device(s).`, `[info] EDL USB scan completed: ${edlDevices.length} interface(s); qdl-rs ${edlBackendAvailable ? 'available' : 'unavailable'}.`, ...(result.message ? [`[error] ${result.message}`] : []), ...(edl.message ? [`[warn] ${edl.message}`] : [])];
      }
    } catch (e) { error = String(e); if (!quiet) logs = [...logs, `[error] ${String(e)}`]; }
    finally { discoveryBusy = false; }
  }
  async function inspectFastbootLayout(serial: string) {
    if (!isTauri() || inspectingLayoutSerial) return;
    inspectingLayoutSerial = serial;
    layoutInspectionError = '';
    try {
      const facts = await invoke<FastbootLayoutFacts>('inspect_fastboot_layout', { serial });
      inspectedLayouts = { ...inspectedLayouts, [serial]: facts };
      logs = [...logs, `[info] Read-only Fastboot layout inspection completed for ${serial}.`];
    } catch (e) {
      layoutInspectionError = String(e);
    } finally { inspectingLayoutSerial = ''; }
  }
  async function loadDeviceProfiles() {
    if (!isTauri()) return;
    try { deviceProfiles = await invoke<DeviceProfile[]>('device_compatibility_catalog'); } catch (e) { logs = [...logs, `[warn] Device profile extensions unavailable: ${String(e)}`]; }
  }
  async function loadCatalog() {
    if (!isTauri()) return;
    try { firmware = await invoke<Firmware[]>('firmware_catalog'); } catch (e) { error = String(e); }
  }
  async function updateCatalog() {
    if (!isTauri()) { catalogStatus = t.downloadNeedsDesktop; return; }
    catalogBusy = true; catalogStatus = lang === 'ru' ? 'Проверка подписи и обновлений…' : 'Verifying signature and checking for updates…';
    try {
      const version = await invoke<number>('update_firmware_catalog');
      await loadCatalog();
      catalogStatus = `${lang === 'ru' ? 'Подписанный каталог обновлён' : 'Signed catalog updated'} · v${version}`;
      logs = [...logs, `[info] Catalog signature verified and version ${version} cached.`];
    } catch (e) {
      catalogStatus = `${lang === 'ru' ? 'Обновление отклонено; используется проверенный локальный каталог' : 'Update rejected; verified local catalog remains active'} · ${String(e)}`;
      logs = [...logs, `[warn] Signed catalog update failed: ${String(e)}`];
    } finally { catalogBusy = false; }
  }
  async function downloadFirmware(record: Firmware) {
    if (!isTauri()) { downloadStatus = t.downloadNeedsDesktop; return; }
    downloadBusy = true;
    activeDownload = record;
    downloadStatus = t.downloading;
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<{ downloaded_bytes: number; total_bytes?: number }>('firmware-download-progress', ({ payload }) => {
        const total = payload.total_bytes ? ` / ${(payload.total_bytes / 1048576).toFixed(0)} MB` : '';
        downloadStatus = `${t.downloading}: ${(payload.downloaded_bytes / 1048576).toFixed(1)} MB${total}`;
      });
      const result = await invoke<{ path: string; bytes: number; sha256: string; trusted_checksum_verified: boolean }>('download_firmware', { codename: record.codename, version: record.version });
      downloadStatus = `${lang === 'ru' ? 'Сохранено' : 'Saved'}: ${result.path} · SHA-256 ${result.trusted_checksum_verified ? (lang === 'ru' ? 'проверен' : 'verified') : (lang === 'ru' ? 'вычислен, источник не публиковал' : 'calculated; source did not publish one')}`;
      logs = [...logs, `[info] Firmware downloaded to ${result.path}; sha256=${result.sha256}; trusted=${result.trusted_checksum_verified}`];
    } catch (e) {
      downloadStatus = String(e).includes('cancelled')
        ? (lang === 'ru' ? 'Загрузка отменена; частичный файл сохранён для продолжения.' : 'Download cancelled; partial file saved for resuming.')
        : String(e);
      logs = [...logs, `[error] Firmware download failed: ${String(e)}`];
    } finally {
      unlisten?.();
      downloadBusy = false;
      activeDownload = null;
    }
  }
  async function cancelFirmwareDownload() {
    const record = activeDownload;
    if (!record || !isTauri()) return;
    try {
      await invoke('cancel_firmware_download', { codename: record.codename, version: record.version });
      downloadStatus = lang === 'ru' ? 'Отправлен запрос отмены загрузки…' : 'Download cancellation requested…';
    } catch (e) {
      downloadStatus = String(e);
    }
  }
  function startRecoveryGuide(record: Firmware) {
    recoveryGuide = record;
    recoveryDeviceConfirmed = false;
    recoveryInstructionsConfirmed = false;
    recoveryArchivePath = '';
    recoveryArchiveSha256 = '';
    recoveryArchiveStatus = '';
    recoveryArchiveAcknowledged = false;
  }
  async function selectRecoveryArchive() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'Recovery ZIP', extensions: ['zip'] }] });
    if (typeof selected !== 'string' || !recoveryGuide) return;
    recoveryArchivePath = selected;
    recoveryArchiveSha256 = '';
    recoveryArchiveAcknowledged = false;
    try {
      recoveryArchiveSha256 = await invoke<string>('hash_recovery_archive', { path: selected });
      const expected = recoveryGuide.sha256?.trim().toLowerCase();
      if (expected) {
        recoveryArchiveStatus = recoveryArchiveSha256.toLowerCase() === expected
          ? (lang === 'ru' ? 'SHA-256 совпадает с опубликованным источником.' : 'SHA-256 matches the published upstream checksum.')
          : (lang === 'ru' ? 'ОШИБКА: SHA-256 не совпадает с источником; не используйте этот архив.' : 'ERROR: SHA-256 does not match upstream; do not use this archive.');
      } else {
        recoveryArchiveStatus = lang === 'ru'
          ? 'Источник не публикует SHA-256. Вычисленный хеш ниже идентифицирует файл, но не подтверждает его подлинность.'
          : 'The source publishes no SHA-256. The computed hash below identifies this file but does not authenticate it.';
      }
    } catch (e) {
      recoveryArchiveStatus = String(e);
    }
  }
  async function importLocalFirmware() {
    if (!isTauri()) { error = t.downloadNeedsDesktop; return; }
    error = '';
    downloadStatus = '';
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'Firmware packages or Fastboot scripts', extensions: ['zip', 'tgz', 'tar', 'gz', 'img', 'bin', 'xml', 'bat', 'sh'] }] });
    if (!selected || Array.isArray(selected)) return;
    const extension = selected.split(/[\\/]/).pop()?.split('.').pop()?.toLowerCase();
    if (extension === 'bat' || extension === 'sh') {
      try {
        const result = await invoke<{ actions: Array<{ kind: string; partition: string; image_path: string; image_size: number; sha256: string | null; argument?: string | null; product_guard?: string | null; line: number }>; executable: boolean }>('analyze_fastboot_script', { scriptPath: selected });
        const preview = result.actions.map((action) => action.kind === 'flash' ? `${action.partition} ← ${action.image_path.split(/[\\/]/).pop()} (${action.image_size} bytes, line ${action.line})` : `${action.kind} ${action.partition}${action.argument ? ` ${action.argument}` : ''} (line ${action.line})`).join('; ');
        fastbootScriptPath = selected;
        flashReview = null; confirmationSerial = '';
        downloadStatus = `${lang === 'ru' ? 'Команды разобраны; скрипт не запускался. Файл передан мастеру Fastboot' : 'Commands parsed; script was not run. File sent to the Fastboot installer'} · ${result.actions.length} · ${preview}`;
        logs = [...logs, `[info] Fastboot ROM script parsed without execution: ${result.actions.length} action(s).`, ...result.actions.map((action) => `[info] script line ${action.line}: ${action.kind} ${action.partition}${action.argument ? ` ${action.argument}` : ''}${action.kind === 'flash' ? ` ${action.image_path}; bytes=${action.image_size}; sha256=${action.sha256}` : ''}; product=${action.product_guard ?? 'unguarded'}`)];
        navigate('flash');
      } catch (e) { downloadStatus = String(e); logs = [...logs, `[error] Fastboot script analysis failed: ${String(e)}`]; }
      return;
    }
    try {
      const result = await invoke<{ kind: string; destination: string; imported_files: number; bytes: number; source_sha256: string; xml_operations: number | null }>('import_firmware', { source: selected });
      const xmlNote = result.xml_operations === null ? '' : ` · XML operations validated=${result.xml_operations}; not executed`;
      downloadStatus = `${t.imported}: ${result.kind} · ${result.imported_files} file(s) · SHA-256 ${result.source_sha256}${xmlNote} · ${result.destination}`;
      logs = [...logs, `[info] Imported ${result.kind} to ${result.destination}; sha256=${result.source_sha256}${xmlNote}`];
    } catch (e) { error = String(e); logs = [...logs, `[error] Firmware import failed: ${String(e)}`]; }
  }
  async function selectFastbootImage() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'Fastboot partition image', extensions: ['img'] }] });
    if (selected && !Array.isArray(selected)) { flashImagePath = selected; flashReview = null; flashStatus = ''; }
  }
  async function selectFastbootScript() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'Fastboot ROM script', extensions: ['bat', 'sh'] }] });
    if (selected && !Array.isArray(selected)) { fastbootScriptPath = selected; flashReview = null; flashStatus = ''; }
  }
  async function prepareFastbootRomPlan() {
    if (!fastbootSelectedSerial || !fastbootScriptPath) return;
    flashBusy = true; flashStatus = lang === 'ru' ? 'Проверка скрипта, файлов и размеров разделов…' : 'Checking script, images and partition sizes…'; flashReview = null; confirmationSerial = '';
    try {
      flashReview = await invoke<FlashReview>('prepare_fastboot_rom_plan', { serial: fastbootSelectedSerial, scriptPath: fastbootScriptPath });
      flashStatus = lang === 'ru' ? `План подготовлен: ${flashReview.plan.actions.length} действий; запись не выполнялась.` : `Plan prepared: ${flashReview.plan.actions.length} actions; no write was issued.`;
      logs = [...logs, `[info] Fastboot ROM dry-run prepared: ${flashReview.plan.actions.length} action(s), serial=${flashReview.plan.device_serial}.`];
    } catch (e) { flashStatus = String(e); logs = [...logs, `[error] Fastboot ROM plan preparation failed: ${String(e)}`]; }
    finally { flashBusy = false; }
  }
  async function prepareFastbootFlash() {
    if (!fastbootSelectedSerial || !flashImagePath) { error = lang === 'ru' ? 'Выберите устройство и .img-файл.' : 'Select a device and a .img file.'; return; }
    flashBusy = true; flashStatus = t.downloading; flashReview = null; confirmationSerial = '';
    try {
      flashReview = await invoke<FlashReview>('prepare_fastboot_flash', { serial: fastbootSelectedSerial, partition: flashPartition, imagePath: flashImagePath });
      flashStatus = '';
      logs = [...logs, `[info] Fastboot dry-run prepared: ${flashReview.plan.device_serial} · ${flashPartition} · sha256=${flashReview.image_sha256}`];
    } catch (e) { flashStatus = String(e); logs = [...logs, `[error] Fastboot plan preparation failed: ${String(e)}`]; }
    finally { flashBusy = false; }
  }
  async function executeFastbootFlash() {
    if (!flashReview || confirmationSerial !== flashReview.plan.device_serial) return;
    flashBusy = true; flashStatus = lang === 'ru' ? 'Выполняется подтверждённый план…' : 'Executing the confirmed plan…'; flashProgress = '';
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<{ index: number; total: number; kind: string; partition: string; status: string; detail?: string | null }>('fastboot-action-progress', ({ payload }) => {
        const step = `${payload.index}/${payload.total}`;
        const action = `${payload.kind} · ${payload.partition}`;
        const status = payload.status === 'started' ? (lang === 'ru' ? 'выполняется' : 'running') : payload.status === 'completed' ? (lang === 'ru' ? 'завершено' : 'completed') : (lang === 'ru' ? 'ошибка' : 'failed');
        flashProgress = `${step} · ${action} · ${status}${payload.detail ? ` · ${payload.detail}` : ''}`;
        if (payload.status === 'failed') logs = [...logs, `[error] Fastboot action ${step} ${action}: ${payload.detail ?? 'unknown error'}`];
      });
      const result = await invoke<{ log: string[]; device_serial: string; partition: string }>('execute_fastboot_flash', { reviewedReview: flashReview, confirmationSerial });
      flashStatus = lang === 'ru' ? 'План завершён.' : 'Plan completed.';
      logs = [...logs, `[info] Fastboot flash completed: ${result.device_serial} · ${result.partition}`, ...result.log.filter(Boolean)];
      flashReview = null; confirmationSerial = '';
    } catch (e) { flashStatus = String(e); logs = [...logs, `[error] Fastboot flash failed: ${String(e)}`]; }
    finally { unlisten?.(); flashBusy = false; }
  }
  async function selectEdlLoader() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'Qualcomm programmer', extensions: ['elf', 'mbn', 'melf'] }] });
    if (selected && !Array.isArray(selected)) edlLoaderPath = selected;
  }
  async function readEdlGpt() {
    const serial = edlSelectedSerial;
    if (!serial || !edlLoaderPath) { error = lang === 'ru' ? 'Нужен выбранный EDL serial и авторизованный программатор.' : 'Select an EDL serial and an authorized programmer.'; return; }
    edlOperation = t.downloading;
    try { edlPartitions = await invoke<EdlPartition[]>('read_edl_gpt', { codename: edlDeviceCodename, loaderPath: edlLoaderPath, storage: edlStorage, lun: Number(edlLun), serial }); edlOperation = ''; logs = [...logs, `[info] EDL GPT read completed: ${edlPartitions.length} partitions.`]; }
    catch (e) { edlOperation = String(e); logs = [...logs, `[error] EDL GPT read failed: ${String(e)}`]; }
  }
  function downloadPartitionCsv() {
    if (!filteredPartitions.length) return;
    const csv = exportPartitionCsv(filteredPartitions, { serial: edlSelectedSerial, storage: edlStorage, lun: Number(edlLun) });
    const url = URL.createObjectURL(new Blob([csv], { type: 'text/csv;charset=utf-8' }));
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = `fckmi-gpt-${edlSelectedSerial.replace(/[^a-zA-Z0-9_-]/g, '_')}-lun${Number(edlLun)}.csv`;
    anchor.click();
    URL.revokeObjectURL(url);
  }
  async function backupEdlPartition() {
    const serial = edlSelectedSerial;
    if (!serial || !edlLoaderPath || !edlPartition) { error = lang === 'ru' ? 'Выберите устройство, программатор и имя раздела.' : 'Select a device, programmer and partition name.'; return; }
    edlOperation = t.downloading;
    try {
      const result = await invoke<{ path: string; bytes: number; sha256: string }>('backup_edl_partition', { codename: edlDeviceCodename, loaderPath: edlLoaderPath, storage: edlStorage, lun: Number(edlLun), serial, partition: edlPartition });
      edlOperation = `${result.path} · ${result.bytes} bytes · SHA-256 ${result.sha256}`;
      logs = [...logs, `[info] EDL partition backup: ${result.path}; sha256=${result.sha256}`];
      await loadBackups();
    } catch (e) { edlOperation = String(e); logs = [...logs, `[error] EDL backup failed: ${String(e)}`]; }
  }
  async function loadBackups() {
    if (!isTauri()) { backups = []; backupStatus = t.downloadNeedsDesktop; return; }
    try { backups = await invoke<BackupEntry[]>('list_backups'); backupStatus = ''; }
    catch (e) { backupStatus = String(e); }
  }
  async function verifyBackup(backup: BackupEntry) {
    verifyingBackup = backup.path;
    try {
      const result = await invoke<{ path: string; bytes: number; sha256: string }>('verify_backup', { path: backup.path });
      backupStatus = `${lang === 'ru' ? 'SHA-256 рассчитан' : 'SHA-256 computed'}: ${result.sha256}`;
      logs = [...logs, `[info] Backup integrity hash: ${result.path}; bytes=${result.bytes}; sha256=${result.sha256}`];
    } catch (e) { backupStatus = String(e); logs = [...logs, `[error] Backup verification failed: ${String(e)}`]; }
    finally { verifyingBackup = ''; }
  }
  async function prepareBackupRestore(backup: BackupEntry) {
    if (!edlLoaderPath || !edlSelectedSerial) {
      backupStatus = lang === 'ru' ? 'Сначала выберите EDL-устройство, программатор, storage и LUN во вкладке «Разделы».' : 'First select the EDL device, programmer, storage and LUN in Partitions.';
      return;
    }
    preparingRestore = backup.path;
    try {
      edlFlashReview = await invoke<EdlFlashReview>('prepare_backup_restore', { path: backup.path, codename: edlDeviceCodename, loaderPath: edlLoaderPath, storage: edlStorage, lun: Number(edlLun), serial: edlSelectedSerial });
      edlConfirmationSerial = '';
      edlConfirmedModel = false; edlConfirmedCodename = '';
      edlOperation = lang === 'ru' ? 'План восстановления проверен; запись не выполнялась.' : 'Restore plan verified; no write was issued.';
      navigate('partitions');
    } catch (e) { backupStatus = String(e); logs = [...logs, `[error] Backup restore plan preparation failed: ${String(e)}`]; }
    finally { preparingRestore = ''; }
  }
  async function selectEdlImage() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'EDL partition image', extensions: ['img', 'bin'] }] });
    if (selected && !Array.isArray(selected)) { edlImagePath = selected; edlFlashReview = null; edlConfirmedModel = false; edlConfirmationSerial = ''; }
  }
  async function selectEdlRawprogram() {
    const selected = await open({ multiple: false, directory: false, filters: [{ name: 'EDL rawprogram XML', extensions: ['xml'] }] });
    if (selected && !Array.isArray(selected)) { edlRawprogramPath = selected; edlFlashReview = null; edlConfirmedModel = false; edlConfirmationSerial = ''; }
  }
  async function prepareEdlRawprogram() {
    if (!edlSelectedSerial || !edlLoaderPath || !edlRawprogramPath) return;
    edlOperation = lang === 'ru' ? 'Проверка XML, SHA-256 и live GPT…' : 'Checking XML, SHA-256 and live GPT…';
    edlFlashReview = null;
    try {
      edlFlashReview = await invoke<EdlFlashReview>('prepare_edl_xml_flash', { codename: edlDeviceCodename, loaderPath: edlLoaderPath, storage: edlStorage, lun: Number(edlLun), serial: edlSelectedSerial, xmlPath: edlRawprogramPath });
      edlConfirmationSerial = ''; edlConfirmedModel = false; edlConfirmedCodename = '';
      edlOperation = (lang === 'ru' ? 'План XML подготовлен: ' : 'XML plan prepared: ') + edlFlashReview.plan.actions.length + (lang === 'ru' ? ' раздел(а); запись не выполнялась.' : ' partition(s); no write was issued.');
    } catch (e) { edlOperation = String(e); logs = [...logs, '[error] EDL rawprogram plan preparation failed: ' + String(e)]; }
  }
  async function prepareEdlFlash() {
    if (!edlSelectedSerial || !edlLoaderPath || !edlPartition || !edlImagePath) return;
    edlOperation = lang === 'ru' ? 'Проверка GPT и SHA-256…' : 'Checking live GPT and SHA-256…'; edlFlashReview = null;
    try {
      edlFlashReview = await invoke<EdlFlashReview>('prepare_edl_flash', { codename: edlDeviceCodename, loaderPath: edlLoaderPath, storage: edlStorage, lun: Number(edlLun), serial: edlSelectedSerial, partition: edlPartition, imagePath: edlImagePath });
      edlConfirmationSerial = ''; edlConfirmedModel = false; edlConfirmedCodename = '';
      edlOperation = lang === 'ru' ? 'План подготовлен; запись не выполнялась.' : 'Plan prepared; no write was issued.';
    } catch (e) { edlOperation = String(e); logs = [...logs, `[error] EDL write plan preparation failed: ${String(e)}`]; }
  }
  async function executeEdlFlash() {
    const selected = edlAction(edlFlashReview);
    if (!edlFlashReview || !selected || edlConfirmationSerial !== edlFlashReview.plan.device_serial || !edlConfirmedModel || edlConfirmedCodename !== edlFlashReview.plan.expected_codename) return;
    edlOperation = lang === 'ru' ? 'Выполняется подтверждённая запись EDL…' : 'Executing owner-confirmed EDL write…';
    try {
      const result = await invoke<{ log: string; sha256: string; bytes: number; partitions: string[] }>('execute_edl_flash', { reviewedPlan: edlFlashReview, confirmationSerial: edlConfirmationSerial, confirmedCodename: edlConfirmedCodename });
      edlOperation = `${lang === 'ru' ? 'Запись завершена' : 'Write completed'} · ${result.partitions.join(', ')} · ${result.bytes} bytes`;
      logs = [...logs, `[warn] Owner-confirmed EDL FlashPlan completed: ${result.partitions.join(', ')}; sha256=${result.sha256}`, result.log];
      edlFlashReview = null; edlConfirmationSerial = ''; edlConfirmedModel = false; edlConfirmedCodename = '';
    } catch (e) { edlOperation = String(e); logs = [...logs, `[error] EDL write failed: ${String(e)}`]; }
  }
  function edlAction(review: EdlFlashReview | null) {
    const action = review?.plan.actions[0];
    if (!action || action.target.transport !== 'edl') return null;
    return { action, target: action.target };
  }
  function navigate(next: string) { page = next; if (next === 'logs') refreshDevices(); if (next === 'backups') loadBackups(); }
  function toggleLanguage() {
    lang = lang === 'en' ? 'ru' : 'en';
    localStorage.setItem('fckmi.language', lang);
  }
  function setExpert(enabled: boolean) {
    expert = enabled;
    localStorage.setItem('fckmi.expert', String(expert));
    if (!expert && ['partitions', 'backups', 'logs'].includes(page)) navigate('overview');
  }
  function toggleExpert() { setExpert(!expert); }
  function toggleAutoDiscovery() {
    autoDiscovery = !autoDiscovery;
    localStorage.setItem('fckmi.auto-discovery', String(autoDiscovery));
  }
  function title(section: string) { return t[section as keyof typeof t] ?? section; }
  $: pageTitle = t[page as keyof typeof t] ?? page;
  function showNotReady() { showSafety = true; }
  onMount(() => {
    const savedLanguage = localStorage.getItem('fckmi.language');
    if (savedLanguage === 'ru' || savedLanguage === 'en') lang = savedLanguage;
    expert = localStorage.getItem('fckmi.expert') === 'true';
    autoDiscovery = localStorage.getItem('fckmi.auto-discovery') !== 'false';
    refreshDevices();
    loadCatalog();
    loadDeviceProfiles();
    const timer = window.setInterval(() => {
      if (isTauri() && autoDiscovery && !flashBusy && !downloadBusy && !catalogBusy) refreshDevices(true);
    }, 5000);
    return () => window.clearInterval(timer);
  });
</script>

<svelte:head><title>FckMI — {pageTitle}</title><meta name="description" content="Open source Xiaomi and Redmi device service utility" /></svelte:head>

<div class="shell">
  <aside class="sidebar">
    <div class="brand"><img src="/branding/icon.svg" alt="FckMI" /><div><strong>FckMI</strong><span>{t.subtitle}</span></div></div>
    <div class="device-pill"><span class="pulse" class:online={devices.length > 0}></span><span>{devices.length ? `${devices.length} ${lang === 'ru' ? 'устройство' : 'device'}` : (lang === 'ru' ? 'Нет устройства' : 'No device')}</span><span class="usb-mini"><Usb size={14}/></span></div>
    <nav aria-label="Main navigation">
      <p class="nav-label">{lang === 'ru' ? 'УСТРОЙСТВО' : 'DEVICE'}</p>
      {#each pages.slice(0, 7) as item, i}
        {#if expert || !['partitions', 'backups'].includes(item)}<button class:active={page === item} class="nav-item" onclick={() => navigate(item)}><svelte:component this={icons[i]} size={17} strokeWidth={1.7}/><span>{title(item)}</span>{#if item === 'devices' && devices.length}<span class="count">{devices.length}</span>{/if}</button>{/if}
      {/each}
      <p class="nav-label second">{lang === 'ru' ? 'ПРИЛОЖЕНИЕ' : 'APPLICATION'}</p>
      {#each pages.slice(7) as item, i}
        {#if expert || item !== 'logs'}<button class:active={page === item} class="nav-item" onclick={() => navigate(item)}><svelte:component this={icons[i + 7]} size={17} strokeWidth={1.7}/><span>{title(item)}</span></button>{/if}
      {/each}
    </nav>
    <div class="sidebar-bottom"><button class="mode-toggle" onclick={toggleExpert}><span class="mode-dot" class:expert></span><span>{expert ? t.modeExpert : t.modeSimple}</span><ChevronDown size={14}/></button><div class="sidebar-foot"><span>FckMI {t.version}</span><span>by blvcksyxx</span></div></div>
  </aside>

  <main class="main">
    <header class="topbar"><div class="breadcrumbs"><span>FckMI</span><span class="slash">/</span><strong>{pageTitle}</strong></div><div class="top-actions"><span class="tool-status"><span class="tiny-dot" class:good={backendAvailable}></span>{t.fastboot}: {backendAvailable ? t.available : t.unavailable}</span><button class="icon-button" title={t.languages} onclick={toggleLanguage}><Languages size={17}/><span>{lang.toUpperCase()}</span></button><button class="avatar" aria-label="About FckMI" onclick={() => navigate('about')}>F</button></div></header>

    <div class="content">
      {#if page === 'overview'}
        <div class="page-heading"><div><div class="eyebrow">{lang === 'ru' ? 'РАБОЧЕЕ ПРОСТРАНСТВО' : 'WORKSPACE'}</div><h1>{t.overview}</h1><p>{lang === 'ru' ? 'Проверка подключения и доступных сценариев обслуживания.' : 'Check connection status and available service workflows.'}</p></div><button class="button secondary" onclick={() => refreshDevices()}><Activity size={16}/>{t.refresh}</button></div>
        {#if error}<div class="alert danger"><TriangleAlert size={17}/>{error}</div>{/if}
        <section class="device-hero"><div class="hero-grid"></div><div class="hero-content"><div class="hero-icon"><Smartphone size={23}/></div><div class="hero-label">{t.connected}</div>{#if devices.length}<h2>{devices[0].model ?? devices[0].codename ?? 'Fastboot device'}</h2><p>{devices[0].serial} · {devices[0].mode}</p>{:else}<h2>{t.noDevice}</h2><p>{t.connect}</p>{/if}<button class="button primary" onclick={() => navigate('devices')}>{t.devices}<span>→</span></button></div><div class="hero-status"><span class="tiny-dot" class:good={devices.length > 0}></span>{devices.length ? (lang === 'ru' ? 'Обнаружено' : 'Detected') : (lang === 'ru' ? 'Ожидание подключения' : 'Waiting for connection')}</div></section>
        <div class="section-head"><div><h3>{lang === 'ru' ? 'Состояние системы' : 'System status'}</h3><p>{lang === 'ru' ? 'Только проверяемые возможности' : 'Verified capabilities only'}</p></div><span class="live-tag"><span class="tiny-dot good"></span>{lang === 'ru' ? 'Локально' : 'Local'}</span></div>
        <div class="status-grid"><div class="status-card"><div class="status-top"><div class="status-icon"><Cable size={17}/></div><span class="status-chip" class:chip-good={backendAvailable}>{backendAvailable ? t.available : t.unavailable}</span></div><h4>{t.fastboot}</h4><p>{t.official}</p>{#if backendMessage}<small>{backendMessage}</small>{/if}</div><div class="status-card"><div class="status-top"><div class="status-icon"><ShieldCheck size={17}/></div><span class="status-chip chip-neutral">{lang === 'ru' ? 'Активно' : 'Active'}</span></div><h4>{t.safeTitle}</h4><p>{t.safeText}</p></div><div class="status-card"><div class="status-top"><div class="status-icon"><Database size={17}/></div><span class="status-chip chip-neutral">{t.local}</span></div><h4>{t.catalog}</h4><p>{firmware.length} {lang === 'ru' ? 'записей в каталоге' : 'catalog records'} · mido</p></div></div>
        <div class="section-head lower"><div><h3>{lang === 'ru' ? 'Быстрый старт' : 'Quick start'}</h3><p>{lang === 'ru' ? 'Последовательность безопасной установки' : 'A safe installation sequence'}</p></div></div>
        <div class="steps"><div><span>01</span><div><strong>{t.simpleStep}</strong><p>{t.simpleBody}</p></div><Check size={16}/></div><div><span>02</span><div><strong>{lang === 'ru' ? 'Проверьте совместимость' : 'Verify compatibility'}</strong><p>{t.profileOnly}</p></div><LockKeyhole size={16}/></div><div><span>03</span><div><strong>{lang === 'ru' ? 'Изучите план перед записью' : 'Review before writing'}</strong><p>{t.safeText}</p></div><ShieldCheck size={16}/></div></div>
        <div class="hardware-note"><TriangleAlert size={16}/><span>{t.hardware}</span><button onclick={() => navigate('about')}>{lang === 'ru' ? 'Подробнее' : 'Details'} →</button></div>
      {:else if page === 'flash'}
        <div class="page-heading"><div><div class="eyebrow">FASTBOOT · FLASHPLAN</div><h1>{t.flash}</h1><p>{lang === 'ru' ? 'Подготовка плана не изменяет устройство. Запись требует отдельного подтверждения серийным номером.' : 'Preparing a plan does not change the device. Writing requires a separate serial-number confirmation.'}</p></div><button class="button secondary" onclick={() => refreshDevices()}><Activity size={16}/>{t.refresh}</button></div>
        <section class="partition-panel flash-panel">
          {#if !profileAllows(devices.find((device) => device.serial === fastbootSelectedSerial)?.codename, 'fastboot.flash') && !profileAllows(devices.find((device) => device.serial === fastbootSelectedSerial)?.codename, 'fastboot.flash_rom')}<p class="firmware-warning">{lang === 'ru' ? 'Профиль устройства пока не разрешает запись. В базе нет подтверждённого списка записываемых разделов для этой модели.' : 'This device profile does not authorize writes yet. No writable partition list has been validated for this model.'}</p>{/if}
          <div class="steps"><div><span>01</span><div><strong>{lang === 'ru' ? 'Подключите mido в Fastboot и выберите его serial' : 'Connect mido in Fastboot and select its serial'}</strong><p>{lang === 'ru' ? 'Модель и разблокировку backend проверяет повторно перед подготовкой плана.' : 'The backend rechecks the model and unlock state before preparing the plan.'}</p></div><Smartphone size={16}/></div><div><span>02</span><div><strong>{lang === 'ru' ? 'Выберите образ или импортируйте flash_all.bat/.sh' : 'Choose an image or import flash_all.bat/.sh'}</strong><p>{lang === 'ru' ? 'Скрипт не исполняется. Flash, erase, wipe, выбор слота и reboot преобразуются в проверяемый план; неизвестные команды блокируются.' : 'The script is never executed. Flash, erase, wipe, slot selection and reboot become reviewed plan actions; unknown commands are rejected.'}</p></div><FileArchive size={16}/></div><div><span>03</span><div><strong>{lang === 'ru' ? 'Сверьте FlashPlan и подтвердите запись отдельно' : 'Review the FlashPlan and confirm the write separately'}</strong><p>{lang === 'ru' ? 'Для каждого раздела нужны live-размер, SHA-256 и точный serial. Отсутствующий размер блокирует план.' : 'Each partition needs a live size, SHA-256 and exact serial. Missing size blocks the plan.'}</p></div><ShieldCheck size={16}/></div></div>
          {#if devices.length === 0}<div class="empty-card"><Smartphone size={22}/><h3>{t.noDevice}</h3><p>{t.connect}</p></div>{:else}
            <div class="partition-controls"><label>{fl.selectDevice}<select bind:value={fastbootSelectedSerial} aria-label={fl.selectDevice}><option value="">{fl.selectDevice}</option>{#each devices as device}<option value={device.serial}>{device.model ?? device.codename ?? 'Fastboot'} · {device.serial} · {device.bootloader_unlocked === true ? 'unlocked' : device.bootloader_unlocked === false ? 'locked' : 'unknown'}</option>{/each}</select></label></div>
            <p>{fl.warning}</p><p>{fl.unlock}</p><p>{fl.allowed}</p>
            <div class="partition-controls"><button class="button secondary" onclick={selectFastbootImage}><FileArchive size={15}/>{flashImagePath ? flashImagePath.split(/[\\/]/).pop() : fl.selectImage}</button><label>{fl.partition}<select bind:value={flashPartition}><option value="boot">boot</option><option value="recovery">recovery</option><option value="system">system</option><option value="vendor">vendor</option></select></label><button class="button primary" disabled={flashBusy || !fastbootSelectedSerial || !flashImagePath} onclick={prepareFastbootFlash}>{fl.prepare}</button></div>
            <div class="partition-controls"><button class="button secondary" onclick={selectFastbootScript}><FileArchive size={15}/>{fastbootScriptPath ? fastbootScriptPath.split(/[\\/]/).pop() : (lang === 'ru' ? 'Выбрать flash_all.bat/.sh' : 'Choose flash_all.bat/.sh')}</button><button class="button primary" disabled={flashBusy || !fastbootSelectedSerial || !fastbootScriptPath} onclick={prepareFastbootRomPlan}>{lang === 'ru' ? 'Подготовить ROM FlashPlan' : 'Prepare ROM FlashPlan'}</button></div>
            {#if flashStatus}<p class="download-status" role="status">{flashStatus}</p>{/if}{#if flashProgress}<p class="download-status" role="status">{flashProgress}</p>{/if}
            {#if flashReview}<div class="flash-review"><h2>{fl.confirmTitle}</h2><dl><dt>{t.model}</dt><dd>{flashReview.device_model} · {flashReview.plan.expected_codename}</dd><dt>{t.serial}</dt><dd>{flashReview.plan.device_serial}</dd><dt>{lang === 'ru' ? 'Операции' : 'Actions'}</dt><dd>{flashReview.plan.actions.length}</dd><dt>Dry-run</dt><dd>{flashReview.plan.dry_run ? (lang === 'ru' ? 'Да · устройство не изменялось' : 'Yes · device not modified') : 'No'}</dd></dl>{#each flashReview.plan.actions as action}<div class="firmware-card"><dl><dt>{lang === 'ru' ? 'Действие' : 'Action'}</dt><dd>{action.kind}{action.argument ? ` · ${action.argument}` : ''}</dd><dt>{fl.partition}</dt><dd>{action.partition}</dd>{#if action.kind === 'flash'}<dt>{lang === 'ru' ? 'Образ' : 'Image'}</dt><dd>{action.image_path}</dd><dt>{lang === 'ru' ? 'Размер файла / раздела' : 'Image / partition size'}</dt><dd>{action.image_size} / {action.partition_size} bytes</dd><dt>SHA-256</dt><dd>{action.expected_sha256}</dd>{#if action.partition.toLowerCase() === 'userdata'}<dt>{lang === 'ru' ? 'Потеря данных' : 'Data loss'}</dt><dd>{lang === 'ru' ? 'Образ заменит содержимое пользовательских данных' : 'Flashing this image replaces user data'}</dd>{/if}{:else if action.kind === 'wipe_userdata' || action.kind === 'erase'}<dt>{lang === 'ru' ? 'Потеря данных' : 'Data loss'}</dt><dd>{lang === 'ru' ? 'Операция очистит раздел' : 'This operation erases a partition'}</dd><dt>{lang === 'ru' ? 'Размер раздела' : 'Partition size'}</dt><dd>{action.partition_size} bytes</dd>{/if}</dl></div>{/each}{#if flashReview.rom_preflight}<section class="firmware-card"><h3>{lang === 'ru' ? 'Совместимость ROM' : 'ROM compatibility'}</h3><p class="muted">{lang === 'ru' ? 'Регион определяется по имени папки ROM, Anti-Rollback — по anti_version.txt. Эти локальные метаданные не являются криптографической проверкой источника.' : 'Region is detected from the ROM folder name and Anti-Rollback from anti_version.txt. These local metadata are not cryptographic source authentication.'}</p><dl><dt>{lang === 'ru' ? 'Регион ROM / устройства' : 'ROM / device region'}</dt><dd>{flashReview.rom_preflight.romRegion ?? (lang === 'ru' ? 'неизвестно' : 'unknown')} / {flashReview.rom_preflight.deviceRegion ?? (lang === 'ru' ? 'неизвестно' : 'unknown')}</dd><dt>{lang === 'ru' ? 'Anti-Rollback ROM / устройства' : 'ROM / device Anti-Rollback'}</dt><dd>{flashReview.rom_preflight.romAntiRollback ?? (lang === 'ru' ? 'неизвестно' : 'unknown')} / {flashReview.rom_preflight.deviceAntiRollback ?? (lang === 'ru' ? 'неизвестно' : 'unknown')}</dd><dt>{lang === 'ru' ? 'Слоты' : 'Slots'}</dt><dd>{flashReview.rom_preflight.slotCount ?? (lang === 'ru' ? 'неизвестно' : 'unknown')}</dd><dt>{lang === 'ru' ? 'Флаг Fastboot secure' : 'Fastboot secure flag'}</dt><dd>{flashReview.rom_preflight.deviceSecure == null ? (lang === 'ru' ? 'неизвестно' : 'unknown') : flashReview.rom_preflight.deviceSecure ? (lang === 'ru' ? 'включён' : 'enabled') : (lang === 'ru' ? 'выключен' : 'disabled')}</dd><dt>{lang === 'ru' ? 'Текущая разметка' : 'Live layout'}</dt><dd>{flashReview.rom_preflight.layoutCompatible ? (lang === 'ru' ? 'совместима' : 'compatible') : (lang === 'ru' ? 'заблокирована' : 'blocked')}</dd><dt>{lang === 'ru' ? 'Подлинность ROM' : 'ROM authenticity'}</dt><dd>{flashReview.rom_preflight.romAuthenticityVerified ? (lang === 'ru' ? 'проверена' : 'verified') : (lang === 'ru' ? 'не подтверждена' : 'not verified')}</dd><dt>AVB</dt><dd>{flashReview.rom_preflight.avbImagePresent ? (lang === 'ru' ? 'образы vbmeta найдены' : 'vbmeta images found') : (lang === 'ru' ? 'vbmeta не обнаружен' : 'no vbmeta image detected')}</dd></dl>{#each flashReview.rom_preflight.blockers as blocker}<p class="firmware-warning">{localizedPreflightBlocker(blocker)}</p>{/each}</section>{/if}{#if !fastbootPlanAllowed(flashReview.plan)}<p class="firmware-warning">{lang === 'ru' ? 'Профиль этого устройства не разрешает одну или несколько операций. Запись заблокирована.' : 'The device profile does not permit one or more actions. Writing is blocked.'}</p>{/if}<label class="confirm-serial">{fl.typeSerial}<input bind:value={confirmationSerial} autocomplete="off" spellcheck="false" placeholder={flashReview.plan.device_serial}/></label><div class="partition-controls"><button class="button secondary" disabled={flashBusy} onclick={() => { flashReview = null; confirmationSerial = ''; flashStatus = ''; }}>{fl.cancel}</button><button class="button primary" disabled={flashBusy || confirmationSerial !== flashReview.plan.device_serial || !fastbootReviewAllowed(flashReview)} onclick={executeFastbootFlash}>{fl.execute}</button></div></div>{/if}
          {/if}
        </section>
      {:else if page === 'firmware'}
        <div class="page-heading"><div><div class="eyebrow">{lang === 'ru' ? 'ПРОВЕРЕННЫЕ ИСТОЧНИКИ' : 'UPSTREAM SOURCES'}</div><h1>{t.firmware}</h1><p>{lang === 'ru' ? 'Показываем только записи с точным codename; профиль не подтверждает совместимость образа.' : 'Only exact-codename records are shown; a profile does not validate image compatibility.'}</p></div><div class="partition-controls"><label>{lang === 'ru' ? 'Устройство для каталога' : 'Catalog device'}<select value={firmwareDeviceCodename} onchange={(event) => { firmwareDeviceCodename = event.currentTarget.value; firmwareTargetManual = true; }}><option value="">{lang === 'ru' ? 'Выберите модель' : 'Select a model'}</option>{#each deviceProfiles as item}<option value={item.codename}>{item.marketing_names.join(' / ')} · {item.codename}</option>{/each}</select></label><button class="button secondary" disabled={catalogBusy} onclick={updateCatalog}><RotateCcw size={16}/>{catalogBusy ? (lang === 'ru' ? 'Проверка…' : 'Checking…') : (lang === 'ru' ? 'Проверить каталог' : 'Check catalog')}</button><button class="button secondary" onclick={importLocalFirmware}><Archive size={16}/>{t.importLocal}</button></div></div>
        {#if catalogStatus}<p class="download-status" role="status">{catalogStatus}</p>{/if}
        {#if downloadStatus}<p class="download-status" role="status">{downloadStatus}</p>{/if}
        {#if downloadBusy}<button class="button secondary" onclick={cancelFirmwareDownload}>{lang === 'ru' ? 'Отменить загрузку' : 'Cancel download'}</button>{/if}
        {#if error}<div class="alert danger" role="alert"><TriangleAlert size={17}/>{error}</div>{/if}
        <div class="search-line"><Search size={17}/><input bind:value={query} placeholder={lang === 'ru' ? 'Поиск по модели или версии' : 'Search by device or version'} /></div>
        {#if firmware.length === 0}<div class="empty-card"><Database size={22}/><h3>{isTauri() ? t.noResults : (lang === 'ru' ? 'Каталог доступен в приложении' : 'Catalog available in desktop app')}</h3><p>{lang === 'ru' ? 'Запись каталога загружается из локальной базы приложения.' : 'The catalog record is loaded from the desktop app bundled data.'}</p></div>{/if}
        {#if !firmwareDeviceCodename}<div class="empty-card"><Database size={22}/><h3>{lang === 'ru' ? 'Сначала выберите модель' : 'Select a model first'}</h3><p>{lang === 'ru' ? 'Каталог не будет подставлять прошивку другого codename.' : 'The catalog will not substitute firmware for another codename.'}</p></div>{:else if filteredFirmware.length === 0}<div class="empty-card"><Database size={22}/><h3>{lang === 'ru' ? 'Проверенных источников для этой модели пока нет' : 'No verified source entries for this model yet'}</h3><p>{lang === 'ru' ? 'Автоматическое совпадение не найдено; ссылка или ROM не будет предложена по сходству названия.' : 'No exact-codename match was found; no ROM or link is suggested by name similarity.'}</p></div>{/if}
        <div class="firmware-list">{#each filteredFirmware as fw}<article class="firmware-card"><div class="firmware-head"><div class="rom-mark">{fw.rom_name.startsWith('MIUI') ? 'MI' : fw.rom_name.includes('crDroid') ? 'cD' : 'EV'}</div><div class="rom-info"><div><h3>{fw.rom_name}</h3><span class="badge">{fw.official ? 'OFFICIAL' : 'UNOFFICIAL'}</span></div><p>{fw.codename} <span>·</span> Android {fw.android_version}</p></div><span class="archive-tag"><span></span>{t.archived}</span></div><div class="firmware-meta"><div><small>{lang === 'ru' ? 'ВЕРСИЯ' : 'VERSION'}</small><b>{fw.version}</b></div><div><small>{lang === 'ru' ? 'ДАТА' : 'RELEASE DATE'}</small><b>{fw.release_date}</b></div><div><small>{lang === 'ru' ? 'ПОДПИСЬ' : 'SIGNATURE'}</small><b>{lang === 'ru' && fw.signature.includes('not listed') ? 'Не указана в каталоге' : fw.signature}</b></div></div><div class="firmware-warning"><TriangleAlert size={15}/><span>{lang === 'ru' && fw.known_issues[0]?.startsWith('Legacy Android 11') ? 'Устаревшая сборка Android 11; изучите примечания проекта и инструкции для устройства.' : fw.known_issues.join(' ')}</span></div><div class="firmware-foot"><span><FileArchive size={15}/>{fw.installation_method}</span><span><Check size={15}/>{fw.sha256 ?? t.unknownHash}</span><button class="button secondary" disabled={downloadBusy || !firmwareDownloadEnabled(fw)} title={!fw.sha256 ? (lang === 'ru' ? 'Скачивание отключено: в подписанном каталоге нет доверенного SHA-256' : 'Download disabled: signed catalog has no trusted SHA-256') : undefined} onclick={() => downloadFirmware(fw)}><Download size={14}/>{downloadBusy ? t.downloading : t.download}</button><a href={fw.source_url} target="_blank" rel="noreferrer">{t.learn}<span>↗</span></a></div></article>{/each}</div>
      {:else if page === 'devices'}
        <div class="page-heading"><div><div class="eyebrow">USB · FASTBOOT · EDL</div><h1>{t.devices}</h1><p>{lang === 'ru' ? 'Обнаружение устройств и чтение доступной информации.' : 'Device discovery and available device information.'}</p></div><button class="button secondary" onclick={() => refreshDevices()}><Activity size={16}/>{t.refresh}</button></div>
        {#if devices.length === 0 && edlDevices.length === 0}<div class="empty-card large"><div class="empty-icon"><Usb size={24}/></div><h3>{t.noDevice}</h3><p>{t.connect}</p><button class="button secondary" onclick={() => refreshDevices()}>{t.retry}</button><div class="backend-msg">{backendMessage}</div><div class="backend-msg">{edlBackendMessage}</div></div>{/if}
        {#each devices as d}<div class="device-row"><div class="device-row-icon"><Smartphone size={20}/></div><div class="device-data"><strong>{d.model ?? d.codename ?? 'Fastboot device'}</strong><span>{d.serial}</span></div><span class="device-mode">{d.mode === 'fastbootd' ? 'Fastbootd' : 'Fastboot'}</span><span class="device-mode">{d.codename ?? '—'}</span><span class="device-mode bootloader-state" class:unlocked={d.bootloader_unlocked === true} class:locked={d.bootloader_unlocked === false}>{lang === 'ru' ? (d.bootloader_unlocked === true ? 'Загрузчик разблокирован' : d.bootloader_unlocked === false ? 'Загрузчик заблокирован' : 'Статус загрузчика неизвестен') : (d.bootloader_unlocked === true ? 'Bootloader unlocked' : d.bootloader_unlocked === false ? 'Bootloader locked' : 'Bootloader unknown')}</span><button class="button secondary" disabled={inspectingLayoutSerial === d.serial} onclick={() => inspectFastbootLayout(d.serial)}>{inspectingLayoutSerial === d.serial ? (lang === 'ru' ? 'Чтение…' : 'Reading…') : (lang === 'ru' ? 'Проверить разметку' : 'Inspect layout')}</button></div>
          {#if inspectedLayouts[d.serial]}{@const facts = inspectedLayouts[d.serial]}<section class="partition-panel"><h3>{lang === 'ru' ? 'Данные Fastboot, только чтение' : 'Read-only Fastboot facts'} · {facts.product ?? 'product unknown'}</h3><p>{lang === 'ru' ? 'A/B слотов' : 'A/B slots'}: {facts.slotCount ?? 'unknown'} · {lang === 'ru' ? 'Текущий слот' : 'Current slot'}: {facts.currentSlot ?? 'unknown'} · Fastbootd: {facts.isUserspace === true ? 'yes' : facts.isUserspace === false ? 'no' : 'unknown'} · secure: {facts.secure === true ? 'yes' : facts.secure === false ? 'no' : 'unknown'} · {lang === 'ru' ? 'Разблокирован' : 'Unlocked'}: {facts.unlocked === true ? 'yes' : facts.unlocked === false ? 'no' : 'unknown'} · ARB: {facts.antiRollbackIndex ?? 'unknown'}</p><div class="backup-list">{#each facts.partitions as part}<article class="device-row"><code>{part.name}</code><span>{part.sizeBytes?.toLocaleString() ?? 'unknown'} bytes</span><span>{lang === 'ru' ? 'слоты' : 'slot'}: {part.hasSlot === true ? 'yes' : part.hasSlot === false ? 'no' : 'unknown'}</span><span>logical: {part.isLogical === true ? 'yes' : part.isLogical === false ? 'no' : 'unknown'}</span><span>{part.partitionType ?? 'type unknown'}</span></article>{/each}</div></section>{/if}
        {/each}
        {#if layoutInspectionError}<p class="download-status" role="status">{layoutInspectionError}</p>{/if}
        {#each edlDevices as d}<div class="device-row"><div class="device-row-icon"><Usb size={20}/></div><div class="device-data"><strong>{d.product ?? (d.product_id === 0x9008 ? 'Qualcomm EDL 9008' : 'Qualcomm Ramdump 900E')}</strong><span>{d.serial ?? (lang === 'ru' ? 'Серийный номер USB недоступен' : 'USB serial unavailable')}</span></div><span class="device-mode">{d.product_id === 0x9008 ? 'EDL 9008' : 'Ramdump'}</span><span class="device-mode">{lang === 'ru' ? 'Модель не определена' : 'Model unknown'}</span></div>{/each}
        <div class="section-head lower"><div><h3>{lang === 'ru' ? 'Совместимость устройств Redmi на Snapdragon' : 'Redmi Snapdragon compatibility'}</h3><p>{lang === 'ru' ? `${filteredDeviceProfiles.length} профилей · наличие профиля не означает поддержку прошивки` : `${filteredDeviceProfiles.length} profiles · a profile does not imply flash support`}</p></div></div>
        <div class="search-line"><Search size={17}/><input bind:value={deviceQuery} aria-label={lang === 'ru' ? 'Поиск устройств' : 'Search devices'} placeholder={lang === 'ru' ? 'Модель, номер, Snapdragon, кодовое имя, регион' : 'Model, number, Snapdragon, codename or region'} /></div>
        <div class="gpt-table-wrap"><table class="gpt-table"><thead><tr><th>{lang === 'ru' ? 'Модель' : 'Model'}</th><th>Codename</th><th>SoC</th><th>{lang === 'ru' ? 'Память' : 'Storage'}</th><th>{lang === 'ru' ? 'Регионы' : 'Regions'}</th><th>{lang === 'ru' ? 'Разметка' : 'Layout'}</th><th>A/B · AVB · ARB</th><th>{lang === 'ru' ? 'Статус и источники' : 'Status and sources'}</th></tr></thead><tbody>{#each filteredDeviceProfiles as item}<tr><td>{item.marketing_names.join(' / ')}</td><td><code>{item.codename}</code></td><td>{item.soc}</td><td>{item.storage}</td><td>{item.regions.join(', ') || '—'}</td><td>{item.partition_scheme} · dynamic: {item.dynamic_partitions} · Fastbootd: {item.fastbootd}</td><td>{item.ab_slots} · {item.avb} · {item.anti_rollback}</td><td><span class="status-chip chip-neutral">{item.support_status.replace('_', ' ')}</span>{#if item.external}<small> · {lang === 'ru' ? 'внешний профиль' : 'external profile'}</small>{/if}<details><summary>{lang === 'ru' ? 'Источники' : 'Sources'}</summary><a href={item.source.model_identity} target="_blank" rel="noreferrer">{lang === 'ru' ? 'Идентификатор и SKU' : 'Identity and SKUs'} ↗</a><br/><a href={item.source.soc_and_storage} target="_blank" rel="noreferrer">{lang === 'ru' ? 'SoC и память' : 'SoC and storage'} ↗</a><small>{item.source.chipset_note}</small><small>{lang === 'ru' ? `Проверенные операции: ${item.verified_operations.join(', ') || 'нет'}` : `Verified operations: ${item.verified_operations.join(', ') || 'none'}`}</small><small>{lang === 'ru' ? `Разрешённые операции: ${item.allowed_operations.join(', ') || 'нет'}` : `Allowed operations: ${item.allowed_operations.join(', ') || 'none'}`}</small><small>{lang === 'ru' ? `Разрешённые для записи разделы: ${item.allowed_partitions.join(', ') || 'нет'}` : `Write-allowed partitions: ${item.allowed_partitions.join(', ') || 'none'}`}</small><small>{lang === 'ru' ? 'Проверенные ROM-ссылки' : 'Verified ROM references'}</small>{#each [...item.firmware_catalog.official_roms, ...item.firmware_catalog.custom_roms] as rom}<a href={rom.url} target="_blank" rel="noreferrer">{rom.name}{rom.version ? ` · ${rom.version}` : ''} ↗</a>{#if rom.source_url}<a href={rom.source_url} target="_blank" rel="noreferrer">{lang === 'ru' ? 'Источник записи' : 'Catalog source'} ↗</a>{/if}{#if rom.checksum}<small>SHA-256: {rom.checksum}</small>{/if}{:else}<small>{item.rom_metadata_status}</small>{/each}</details></td></tr>{/each}</tbody></table>{#if !filteredDeviceProfiles.length}<p class="muted">{lang === 'ru' ? 'Совпадений нет.' : 'No matching devices.'}</p>{/if}</div>
        <p class="muted">{lang === 'ru' ? 'Anti-Rollback и AVB сверяются только по достоверным данным прошивки и устройства. Сейчас неизвестные значения не позволяют включить запись. Каталоги MIUI/HyperOS, кастомных ROM и EDL-программаторов добавляются только после проверки прямого первоисточника.' : 'Anti-Rollback and AVB require trustworthy device and firmware data. Unknown values keep writes blocked. MIUI/HyperOS, custom ROM and EDL programmer entries are added only after their primary sources are verified.'}</p>
      {:else if page === 'partitions'}
        <div class="page-heading"><div><div class="eyebrow">EDL · GPT / BACKUP / REVIEWED WRITE</div><h1>{t.partitions}</h1><p>{t.edlIdentity}</p></div><button class="button secondary" onclick={() => refreshDevices()}><Activity size={16}/>{t.refresh}</button></div>
        <section class="partition-panel">
          <label class="select-label">{lang === 'ru' ? 'Выбранный профиль для EDL-проверки (USB не определяет модель)' : 'Selected EDL profile (USB does not identify the model)'}<select bind:value={edlDeviceCodename}>{#each deviceProfiles as profile}<option value={profile.codename}>{profile.marketing_names.join(' / ')} · {profile.codename}</option>{/each}</select></label><p class="firmware-warning">{lang === 'ru' ? 'EDL не идентифицирует модель. Запись отключена, пока профиль не содержит явного разрешения и списка разделов.' : 'EDL does not identify the model. Writing stays disabled until the profile explicitly authorizes the operation and partitions.'}</p><p>{t.chooseEdl}</p>{#if edlDevices.length}<div class="partition-controls"><label>{lang === 'ru' ? 'Устройство' : 'Device'}<select bind:value={edlSelectedSerial} aria-label="EDL device"><option value="">{lang === 'ru' ? 'Выбрать устройство' : 'Select device'}</option>{#each edlDevices.filter((device) => device.qdl_serial) as device}<option value={device.qdl_serial}>{device.product ?? 'Qualcomm EDL'} · {device.qdl_serial}</option>{/each}</select></label></div>{/if}
          <div class="partition-controls"><button class="button secondary" onclick={selectEdlLoader}><Archive size={15}/>{edlLoaderPath ? edlLoaderPath.split(/[\\/]/).pop() : t.selectLoader}</button><select bind:value={edlStorage} aria-label="Storage type"><option value="emmc">eMMC</option><option value="ufs">UFS</option><option value="nvme">NVMe</option><option value="nand">NAND</option></select><label>LUN <input type="number" min="0" max="255" bind:value={edlLun}/></label><button class="button primary" disabled={!edlBackendAvailable || !edlLoaderPath || !edlSelectedSerial} onclick={readEdlGpt}>{t.readGpt}</button></div>
          {#if edlPartitions.length}<div class="partition-controls"><div class="search-line"><Search size={16}/><input bind:value={partitionQuery} aria-label={lang === 'ru' ? 'Фильтр разделов' : 'Filter partitions'} placeholder={lang === 'ru' ? 'Фильтр по имени, номеру или сектору' : 'Filter by name, index or sector'} /></div><button class="button secondary" disabled={!filteredPartitions.length} onclick={downloadPartitionCsv}>{lang === 'ru' ? 'Экспорт CSV' : 'Export CSV'}</button></div><div class="gpt-table-wrap"><table class="gpt-table"><thead><tr><th>#</th><th>{t.partitionName}</th><th>{lang === 'ru' ? 'Начальный сектор' : 'Start sector'}</th><th>{lang === 'ru' ? 'Размер' : 'Size'}</th></tr></thead><tbody>{#each filteredPartitions as partition}<tr><td>{partition.index}</td><td>{partition.name}</td><td>{partition.start_sector}</td><td>{(partition.size_bytes / 1048576).toFixed(2)} MiB</td></tr>{/each}</tbody></table>{#if !filteredPartitions.length}<p class="muted">{lang === 'ru' ? 'Совпадений нет.' : 'No partitions match.'}</p>{/if}</div><div class="partition-controls"><label>{t.partitionName}<select bind:value={edlPartition}>{#each edlPartitions as partition}<option value={partition.name}>{partition.name}</option>{/each}</select></label><button class="button secondary" disabled={!edlPartition} onclick={backupEdlPartition}>{t.backupPartition}</button><button class="button secondary" onclick={selectEdlImage}>{edlImagePath ? edlImagePath.split(/[\\/]/).pop() : (lang === 'ru' ? 'Выбрать .img/.bin' : 'Select .img/.bin')}</button><button class="button primary" disabled={!edlPartition || !edlImagePath || !edlSelectedSerial || !edlLoaderPath || !profileAllows(edlDeviceCodename, 'edl.review_flash_plan')} onclick={prepareEdlFlash}>{lang === 'ru' ? 'Подготовить план EDL' : 'Prepare EDL plan'}</button></div><div class="partition-controls"><button class="button secondary" onclick={selectEdlRawprogram}>{edlRawprogramPath ? edlRawprogramPath.split(/[\\/]/).pop() : (lang === 'ru' ? 'Выбрать rawprogram XML' : 'Select rawprogram XML')}</button><button class="button primary" disabled={!edlRawprogramPath || !edlSelectedSerial || !edlLoaderPath} onclick={prepareEdlRawprogram}>{lang === 'ru' ? 'Проверить XML и план' : 'Validate XML and plan'}</button><small>{lang === 'ru' ? 'Будут приняты только целые образы разделов с точным совпадением live GPT; patch и частичные операции не исполняются.' : 'Only whole partition images that exactly match live GPT are accepted; patch and partial operations are not executed.'}</small></div>{/if}
          {#if edlFlashReview}<div class="flash-review"><h2>{lang === 'ru' ? 'Проверка записи EDL' : 'Review EDL write'}</h2><p class="firmware-warning">{lang === 'ru' ? 'EDL не определяет модель телефона. Проверьте выбранное codename и региональный вариант. Ошибка может повредить устройство.' : 'EDL does not identify the handset model. Verify the selected codename and regional variant. Continuing can permanently damage the device.'}</p><dl><dt>{t.serial}</dt><dd>{edlFlashReview.plan.device_serial}</dd><dt>{lang === 'ru' ? 'Число операций' : 'Number of actions'}</dt><dd>{edlFlashReview.plan.actions.length}</dd><dt>Dry-run</dt><dd>{edlFlashReview.plan.dry_run ? (lang === 'ru' ? 'Да · запись не выполнялась' : 'Yes · no write issued') : 'No'}</dd></dl>{#each edlFlashReview.plan.actions as action}<div class="firmware-card"><dl><dt>{t.partitionName}</dt><dd>{action.partition}</dd><dt>{lang === 'ru' ? 'LUN / сектор' : 'LUN / sector'}</dt><dd>{action.target.transport === 'edl' ? action.target.lun + ' / ' + action.target.start_sector : 'invalid target'}</dd><dt>{lang === 'ru' ? 'Образ / размер раздела' : 'Image / partition size'}</dt><dd>{action.image_path} · {action.image_size} / {action.partition_size} bytes</dd><dt>SHA-256</dt><dd>{action.expected_sha256}</dd></dl></div>{/each}<label class="confirm-serial"><input type="checkbox" bind:checked={edlConfirmedModel}/>{lang === 'ru' ? `Я подтвердил модель ${edlFlashReview.plan.expected_codename}, авторизацию программатора и проверил каждый образ и раздел.` : `I verified this is ${edlFlashReview.plan.expected_codename}, I am authorized to use this programmer, and reviewed every image and partition in this plan.`}</label><label class="confirm-serial">{lang === 'ru' ? 'Введите codename для подтверждения модели' : 'Type the codename to confirm the model'}<input bind:value={edlConfirmedCodename} autocomplete="off" spellcheck="false" placeholder={edlFlashReview.plan.expected_codename}/></label><label class="confirm-serial">{lang === 'ru' ? 'Введите точный EDL serial' : 'Type the exact EDL serial'}<input bind:value={edlConfirmationSerial} autocomplete="off" spellcheck="false" placeholder={edlFlashReview.plan.device_serial}/></label><div class="partition-controls"><button class="button secondary" onclick={() => { edlFlashReview = null; edlConfirmationSerial = ''; edlConfirmedModel = false; }}>{fl.cancel}</button><button class="button primary" disabled={edlConfirmationSerial !== edlFlashReview.plan.device_serial || !edlConfirmedModel || edlConfirmedCodename !== edlFlashReview.plan.expected_codename || !profileAllows(edlFlashReview.plan.expected_codename, edlFlashReview.plan.operation)} onclick={executeEdlFlash}>{lang === 'ru' ? 'Записать через EDL' : 'Write through EDL'}</button></div></div>{/if}
          {#if edlOperation}<p class="download-status" role="status">{edlOperation}</p>{/if}{#if edlBackendMessage}<p class="backend-msg">{edlBackendMessage}</p>{/if}
        </section>
      {:else if page === 'settings'}
        <div class="page-heading"><div><div class="eyebrow">LOCAL · DEVICE PREFERENCES</div><h1>{t.settings}</h1><p>{lang === 'ru' ? 'Настройки сохраняются локально в профиле приложения.' : 'Preferences are stored locally in the application profile.'}</p></div></div>
        <section class="partition-panel">
          <div class="partition-controls"><label>{t.languages}<select value={lang} onchange={(event) => { lang = event.currentTarget.value as 'en' | 'ru'; localStorage.setItem('fckmi.language', lang); }}><option value="en">English</option><option value="ru">Русский</option></select></label></div>
          <div class="partition-controls"><label>{lang === 'ru' ? 'Режим интерфейса' : 'Interface mode'}<select value={expert ? 'expert' : 'simple'} onchange={(event) => setExpert(event.currentTarget.value === 'expert')}><option value="simple">{t.modeSimple}</option><option value="expert">{t.modeExpert}</option></select></label></div><p class="muted">{t.modeAdvancedInfo}</p>
          <div class="partition-controls"><label>{lang === 'ru' ? 'Обнаружение USB' : 'USB discovery'}<select value={autoDiscovery ? 'on' : 'off'} onchange={(event) => { autoDiscovery = event.currentTarget.value === 'on'; localStorage.setItem('fckmi.auto-discovery', String(autoDiscovery)); }}><option value="on">{lang === 'ru' ? 'Автоматически, раз в 5 секунд' : 'Automatic, every 5 seconds'}</option><option value="off">{lang === 'ru' ? 'Только вручную' : 'Manual only'}</option></select></label></div>
        </section>
      {:else if page === 'backups'}
        <div class="page-heading"><div><div class="eyebrow">EDL · LOCAL BACKUPS</div><h1>{t.backups}</h1><p>{lang === 'ru' ? 'Локальные резервные копии разделов. Проверка пересчитывает SHA-256 исходного файла.' : 'Local partition backups. Verification recomputes SHA-256 from the stored file.'}</p></div><button class="button secondary" onclick={loadBackups}><Activity size={16}/>{t.refresh}</button></div>
        {#if backupStatus}<p class="download-status" role="status">{backupStatus}</p>{/if}
        {#if backups.length === 0}<div class="empty-card large"><div class="empty-icon"><Archive size={23}/></div><h3>{lang === 'ru' ? 'Резервных копий пока нет' : 'No backups yet'}</h3><p>{lang === 'ru' ? 'Подключите авторизованный EDL backend, прочитайте GPT и создайте копию раздела во вкладке «Разделы».' : 'Connect an authorized EDL backend, read GPT, and create a partition backup from Partitions.'}</p><button class="button secondary" onclick={() => navigate('partitions')}>{t.partitions} →</button></div>{:else}
          <div class="backup-list">{#each backups as backup}<article class="device-row backup-row"><div class="device-row-icon"><Archive size={18}/></div><div class="device-data"><strong>{backup.name}</strong><span>{backup.path}</span></div><span class="device-mode">{(backup.bytes / 1048576).toFixed(2)} MiB</span><button class="button secondary" disabled={verifyingBackup === backup.path} onclick={() => verifyBackup(backup)}>{verifyingBackup === backup.path ? (lang === 'ru' ? 'Проверка…' : 'Verifying…') : (lang === 'ru' ? 'Проверить SHA-256' : 'Verify SHA-256')}</button><button class="button secondary" disabled={preparingRestore === backup.path} onclick={() => prepareBackupRestore(backup)}>{preparingRestore === backup.path ? (lang === 'ru' ? 'Подготовка…' : 'Preparing…') : (lang === 'ru' ? 'Подготовить восстановление' : 'Prepare restore')}</button></article>{/each}</div>
        {/if}
      {:else if page === 'recovery'}
        <div class="page-heading"><div><div class="eyebrow">MIDO · RECOVERY ZIP</div><h1>{t.recovery}</h1><p>{lang === 'ru' ? 'ZIP-прошивки устанавливаются только через совместимое recovery. FckMI не передаёт их в Fastboot или EDL.' : 'Recovery ZIPs are installed through a compatible recovery only. FckMI never sends them to Fastboot or EDL.'}</p></div><button class="button secondary" onclick={() => navigate('firmware')}>{t.firmware} →</button></div>
        <section class="partition-panel"><h3>{lang === 'ru' ? 'Мастер установки Recovery ZIP' : 'Recovery ZIP installation guide'}</h3>
          <p>{lang === 'ru' ? 'Выберите пакет ниже, чтобы открыть пошаговую проверку. Этот мастер только помогает сверить условия и открыть первоисточник; установку выполняют вручную в recovery.' : 'Choose a package below to start a guided preflight. This guide checks prerequisites and opens the upstream source; installation is performed manually in recovery.'}</p>
          {#if recoveryGuide}<div class="flash-review" aria-live="polite"><h3>{recoveryGuide.rom_name} · {recoveryGuide.version}</h3><p>{recoveryGuide.codename} · Android {recoveryGuide.android_version}</p><p class="firmware-warning">{recoveryGuide.known_issues.join(' ')}</p>
            <label class="confirm-serial"><input type="checkbox" bind:checked={recoveryDeviceConfirmed} disabled={!devices.some((device) => device.codename === 'mido')}/>{lang === 'ru' ? 'Fastboot обнаружил именно mido (подключённый профиль mido)' : 'Fastboot detected this device as mido (connected mido profile)'}</label>
            <label class="confirm-serial"><input type="checkbox" bind:checked={recoveryInstructionsConfirmed}/>{lang === 'ru' ? 'Я прочитал инструкции проекта для этой версии и подтвердил требования к recovery и базовой прошивке' : 'I read the project instructions for this release and confirmed its recovery and firmware-base requirements'}</label>
            <div class="partition-controls"><button class="button secondary" onclick={selectRecoveryArchive}>{recoveryArchivePath ? recoveryArchivePath.split(/[\\/]/).pop() : (lang === 'ru' ? 'Выбрать Recovery ZIP и проверить SHA-256' : 'Choose Recovery ZIP and check SHA-256')}</button><button class="button secondary" onclick={() => recoveryGuide && downloadFirmware(recoveryGuide)} disabled={downloadBusy || !firmwareDownloadEnabled(recoveryGuide)}><Download size={14}/>{downloadBusy ? t.downloading : t.download}</button></div>
            {#if recoveryArchiveSha256}<p><strong>SHA-256:</strong> <code>{recoveryArchiveSha256}</code></p>{/if}{#if recoveryArchiveStatus}<p class:firmware-warning={recoveryGuide.sha256 && recoveryArchiveSha256.toLowerCase() !== recoveryGuide.sha256.toLowerCase()} role="status">{recoveryArchiveStatus}</p>{/if}
            {#if !recoveryGuide.sha256 && recoveryArchiveSha256}<label class="confirm-serial"><input type="checkbox" bind:checked={recoveryArchiveAcknowledged}/>{lang === 'ru' ? 'Я понимаю, что источник не опубликовал контрольный SHA-256 и вычисленный локальный хеш не доказывает подлинность ZIP' : 'I understand the source did not publish a trusted SHA-256 and this locally computed hash does not prove the ZIP is authentic'}</label>{/if}
            <div class="partition-controls">{#if recoveryDeviceConfirmed && recoveryInstructionsConfirmed && recoveryArchiveAccepted}<a class="button primary" href={recoveryGuide.source_url} target="_blank" rel="noreferrer">{lang === 'ru' ? 'Открыть источник и инструкции ↗' : 'Open upstream source and instructions ↗'}</a>{:else}<button class="button primary" disabled>{lang === 'ru' ? 'Сначала завершите проверки' : 'Complete the checks first'}</button>{/if}<button class="button secondary" onclick={() => startRecoveryGuide(recoveryGuide!)}>{lang === 'ru' ? 'Сбросить' : 'Reset'}</button></div>
            <p class="muted">{lang === 'ru' ? 'Никакие команды записи не выполняются. Если источник не подтверждает совместимость, остановитесь.' : 'No write commands are run. Stop if upstream does not confirm compatibility.'}</p>
          </div>{/if}
        </section>
        <h3 class="section-title">{lang === 'ru' ? 'Recovery-пакеты для mido' : 'Recovery packages for mido'}</h3>
        {#each firmware.filter((record) => record.codename === 'mido' && record.installation_method.toLowerCase().includes('recovery')) as fw}<article class="firmware-card"><div class="firmware-head"><div class="rom-mark">{fw.rom_name.startsWith('MIUI') ? 'MI' : fw.rom_name.includes('crDroid') ? 'cD' : 'EV'}</div><div class="rom-info"><div><h3>{fw.rom_name}</h3><span class="badge">{fw.official ? 'OFFICIAL' : 'UNOFFICIAL'}</span></div><p>{fw.codename} · Android {fw.android_version} · {fw.version}</p></div><span class="archive-tag"><span></span>{t.archived}</span></div><p class="firmware-warning">{fw.known_issues.join(' ')}</p><div class="firmware-foot"><span><Check size={15}/>{fw.sha256 ?? t.unknownHash}</span><button class="button secondary" onclick={() => startRecoveryGuide(fw)}>{lang === 'ru' ? 'Начать проверку' : 'Start preflight'}</button><a href={fw.source_url} target="_blank" rel="noreferrer">{lang === 'ru' ? 'Источник' : 'Source'} ↗</a></div></article>{/each}
      {:else if page === 'logs'}
        <div class="page-heading"><div><div class="eyebrow">{lang === 'ru' ? 'СИСТЕМНЫЕ СОБЫТИЯ' : 'SYSTEM EVENTS'}</div><h1>{t.logs}</h1><p>{lang === 'ru' ? 'Вывод реальных вызовов обнаружения устройства.' : 'Output from real device discovery calls.'}</p></div><button class="button secondary" onclick={() => refreshDevices()}><Activity size={16}/>{t.refresh}</button></div><div class="terminal"><div class="terminal-bar"><span></span><span></span><span></span><b>fckmi · backend</b><button onclick={() => logs = []}><X size={14}/></button></div><div class="terminal-body">{#if logs.length}{#each logs as line}<p><span class="prompt">›</span>{line}</p>{/each}{:else}<p class="muted">{t.emptyLogs}</p>{/if}</div></div>
      {:else if page === 'about'}
        <div class="page-heading"><div><div class="eyebrow">OPEN SOURCE · GPL-3.0</div><h1>{t.about}</h1><p>{lang === 'ru' ? 'Инструмент обслуживания смартфонов Xiaomi и Redmi на Qualcomm.' : 'A service utility for Qualcomm-based Xiaomi and Redmi devices.'}</p></div></div><div class="about-card"><img src="/branding/logo.svg" alt="FckMI logo"/><p>{lang === 'ru' ? 'FckMI — бесплатное приложение с открытым исходным кодом. Совместимость указывается только для проверенных профилей.' : 'FckMI is free, open source software. Device compatibility is listed only for verified profiles.'}</p><a href="https://github.com/blvcksyxx/FckMI" target="_blank" rel="noreferrer"><Code2 size={16}/> GitHub <span>↗</span></a><div class="about-facts"><span>Version <b>0.1.0</b></span><span>License <b>GPL-3.0</b></span><span>Author <b>blvcksyxx</b></span></div><div class="hardware-note"><TriangleAlert size={16}/><span>{t.hardware}</span></div></div>
      {:else}
        <div class="page-heading"><div><div class="eyebrow">{lang === 'ru' ? 'СЦЕНАРИЙ УСТРОЙСТВА' : 'DEVICE WORKFLOW'}</div><h1>{title(page)}</h1><p>{t.select}</p></div></div><div class="empty-card large"><div class="empty-icon"><Code2 size={23}/></div><span class="coming-tag">{t.unsupported}</span><h3>{t.coming}</h3><p>{t.comingText}</p>{#if page === 'recovery'}<p class="recovery-note"><BookOpen size={15}/>{lang === 'ru' ? 'Recovery ZIP не прошивается командами Fastboot или EDL. Установка выполняется пользователем в совместимом recovery.' : 'Recovery ZIPs are not flashed through Fastboot or EDL. The user installs them through a compatible recovery.'}</p>{/if}</div>
      {/if}
      <footer class="content-footer"><span>FckMI © 2026 blvcksyxx</span><span>{lang === 'ru' ? 'Без аккаунтов · Без телеметрии · Бесплатно' : 'No accounts · No telemetry · Free'} </span></footer>
    </div>
  </main>
</div>

{#if showSafety}<div class="modal-backdrop" role="presentation"><div class="modal" role="dialog" aria-modal="true" tabindex="-1"><button class="modal-close" onclick={() => showSafety = false}><X size={17}/></button><div class="modal-icon"><ShieldCheck size={22}/></div><h2>{t.safeTitle}</h2><p>{t.safeText}</p><p>{t.comingText}</p><button class="button primary" onclick={() => showSafety = false}>{lang === 'ru' ? 'Понятно' : 'Understood'}</button></div></div>{/if}
