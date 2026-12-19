// Все строки окна, побуквенно из egui-версии (ui.rs, ui_lists.rs, ui_overlays.rs).

const plural = (n: number, one: string, few: string, many: string) => {
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return one;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return few;
  return many;
};

export const T = {
  save: "Сохранить",
  proxyPlaceholder: "Вставьте прокси",
  edit: "Изменить",
  use: "Использовать",
  apps: "Программы",
  terminal: "Терминал",
  application: "Приложение",
  autostart: "Запускать при входе",
  diagnostics: "Диагностика",
  copyDiagnostics: "Скопировать диагностику",
  diagnosticsCopied: "Диагностика скопирована",
  staleService: "Служба релея указывает на старый путь",
  refreshService: "Обновить службу",
  wrapperPathCopied: "Путь обёртки скопирован",
  copyPath: "Скопировать путь",
  open: "Открыть",
  cancel: "Отмена",
  proxyFor: (name: string) => `Прокси для ${name}`,
  checking: "Проверяю",
  wrongPassword: "Неверный пароль",
  works: "Работает",
  noAnswer: "Не отвечает",
  wrongCountry: "Не та страна",
  fromPrevious: "С прошлой установки",
  restartTerminal: "Перезапустите терминал и редактор",
  recheck: "Проверить снова",
  proxyChanged: "Прокси сменился — перевключите",
  vpnConfirm:
    "В системе уже включён прокси (обычно его ставит VPN). Всё равно включить?",
  enable: "Включить",
  restart: "Перезапустить",
  restartApp: (name: string, on: boolean) =>
    `Перезапустить ${name}, чтобы ${on ? "он пошёл через прокси" : "он пошёл напрямую"}?`,
  activeCount: (n: number) =>
    `${n} ${plural(n, "активный", "активных", "активных")}`,
  countOf: (active: number, total: number) => `${active} из ${total}`,
  viaProxy: (country?: string) =>
    country ? `Через прокси · ${country}` : "Через прокси",
  direct: "Напрямую",
  proxySettings: "Настройки прокси",
  proxySettingsTitle: "Настройка прокси",
  backToStatus: "Назад к статусу",
  addProfile: "+ Добавить",
  serverProfiles: "Профили серверов",
  connectionParams: "Параметры подключения",
  protocol: "Протокол",
  host: "Хост",
  port: "Порт",
  username: "Логин",
  password: "Пароль",
  testConnection: "Проверить",
  available: (ms?: number | null) =>
    ms == null ? "Доступен" : `Доступен · ${ms} ms`,
  saveAndApply: "Сохранить и применить",
  manualSetup: "Настроить вручную",
};
