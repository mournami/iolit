# Iolit на домашних роутерах и телевизорах

Срез на 23 декабря 2026 года. Для первого испытания на реальном железе я бы взял **Cudy WR3000H v1 с уже установленной OpenWrt**. Для второго направления — **Keenetic Hopper KN-3811 или Netcraze Ultra NC-1812 со штатной ОС и Entware**. Для отдельного приложения на ТВ — **Android TV / Google TV**. Это план испытаний. Пока ни одна физическая модель не прошла полный цикл проверки Iolit.

Если цель — смотреть видео на телевизоре, сначала проверяем путь через роутер. Телевизору достаточно выходить в интернет через него. Это работает на уровне домашней сети и не требует установки программы на телевизор. На другой сети или через собственный VPN телевизора результат может отличаться. Подбор с роутера проверяет доступность отдельных соединений. Загрузку видео, перемотку и голосовые звонки нужно проверять отдельно.

## Что определяет приоритет в России

По [данным М.Видео за первое полугодие 2026 года](https://www.mvideoeldorado.ru/ru/press-centr/press-relizy/detail/4382), среди всех проданных коммуникационных устройств по количеству лидируют TP-Link (20%) и Keenetic вместе с Netcraze (10%). В пятёрке также Huawei, Mi и Cudy. Домашние роутеры составляют 56% этой категории. Эти проценты нельзя переносить на доли отдельных роутеров или установленных прошивок.

Среди [умных телевизоров и панелей в I квартале 2026 года](https://www.mvideoeldorado.ru/fileadmin/user_upload/news-060526.pdf#page=1) по количеству проданных устройств лидировали Haier, Xiaomi, Hisense и TCL. В испытания включаем российские платформы Яндекса и Сбера. Регион поставки, год и полный индекс модели важнее логотипа.

## Почему важна одна буква в названии

В тестовой сборке 0.6.3 распакованный архив ARM64 занимает около 7263 КиБ. С учётом отката мастер требует чуть больше 16 МиБ **свободного** места и показывает 17 МБ после округления вверх. До покупки сверить точный индекс, ревизию, чип памяти и объём свободного раздела на установленной прошивке.

| Модель | Флеш-память по спецификации | Решение |
|---|---|---|
| [Cudy WR3000 1.0](https://www.cudy.com/en-us/products/wr3000-1-0) | 16 МБ NOR | Даже при наличии [образа OpenWrt](https://firmware-selector.openwrt.org/?id=cudy_wr3000-v1&target=mediatek%2Ffilogic) стандартного внутреннего хранилища не хватит. |
| [Cudy WR3000H 1.0](https://www.cudy.com/en-us/products/wr3000h-1-0) | 128 МБ NAND и 256 МБ ОЗУ | Кандидат на испытания. Проверить свободное место именно в разделе для /opt и совместимость ревизии с выбранной OpenWrt. |

## Где можно запускать стороннее ПО

| Платформа и примеры | Что доступно | Что это значит для Iolit |
|---|---|---|
| OpenWrt на ARM64 и ARMv7 | [firewall4 и nftables](https://lists.openwrt.org/pipermail/openwrt-announce/2022-September/000032.html), пакеты, procd | Основной путь установки. Проверена виртуальная машина ARM64 с OpenWrt 25.12.6. Для ARMv7 есть тестовый архив. |
| [Cudy WR3000H v1](https://firmware-selector.openwrt.org/?id=cudy_wr3000h-v1&target=mediatek%2Ffilogic&version=25.12.0) и [Xiaomi Mi Router AX3000T](https://firmware-selector.openwrt.org/?id=xiaomi_mi-router-ax3000t&target=mediatek%2Ffilogic) | Для отдельных ревизий есть образы OpenWrt под MediaTek Filogic | Испытать первыми на уже установленной OpenWrt. У Xiaomi проверить точную ревизию. [Таблица оборудования OpenWrt](https://toh.openwrt.org/?brand=xiaomi&view=normal) отдельно предупреждает о RD03v2 на Qualcomm. Автоматическую перепрошивку не предлагаем. |
| [TP-Link Archer C6 v3](https://firmware-selector.openwrt.org/?id=tplink_archer-c6-v3&target=ramips%2Fmt7621), [Archer AX23 v1](https://firmware-selector.openwrt.org/?id=tplink_archer-ax23-v1&target=ramips%2Fmt7621&version=24.10.0), [Keenetic KN-3010](https://firmware-selector.openwrt.org/?id=keenetic_kn-3010&target=ramips%2Fmt7621&version=24.10.5) | Есть образы OpenWrt для ramips/mt7621 | Понадобится MIPS little-endian. Проверить Rust, ABI, бинарник двигателя и размер во флеше. Для малой памяти оценить вариант с управлением с ПК без локальных веб-ресурсов. |
| [Keenetic Hopper KN-3811](https://keenetic.com/en/keenetic-hopper), [Titan KN-1812](https://keenetic.com/en/keenetic-titan), [Netcraze Ultra NC-1812](https://netcraze.ru/ru/netcraze-ultra) | [OPKG и внешний диск](https://support.keenetic.com/titan/kn-1812/en/18481-opkg.html), для части моделей [встроенная NAND](https://support.netcraze.ru/ultra/nc-1812/ru/18482-installing-opkg-entware-in-the-router-s-internal-memory.html), [события NDMS](https://support.netcraze.ru/ultra/nc-1812/ru/42407-opkg-component-description.html) | Реализован экспериментальный установщик для Entware на ARM. Проверка на конкретных моделях ещё впереди. |
| [Netcraze Viva NC-1913](https://netcraze.ru/ru/netcraze-viva) | [Entware во внутренней памяти](https://support.netcraze.ru/viva/nc-1913/ru/18482-installing-opkg-entware-in-the-router-s-internal-memory.html), процессор MT7621A | Полезная вторая цель для MIPS. Нужна и адаптация к NDMS. |
| [GL.iNet Flint 2](https://docs.gl-inet.com/router/en/4/user_guide/gl-mt6000/) | [Установка плагинов](https://docs.gl-inet.com/router/en/4/interface_guide/plugins/) | Проверять заводскую ветку и чистую OpenWrt отдельно. Сверить версию фаервола, репозиторий модулей для текущего ядра и ускорение. |
| [Asuswrt-Merlin](https://gnuton.asuswrt-merlin.net/features/), [FreshTomato](https://www.wiki.freshtomato.org/doku.php/entware_installation_usage), [OpenPadavan](https://github.com/OpenPadavan/padavan/blob/main/README.md) | Entware на поддерживаемых устройствах и сборках | Есть общий режим «Другая с Entware» при доступе root. Проверить хранилище, автозапуск, iptables, NFQUEUE и восстановление правил после переподключения. Штатный ASUSWRT проверять отдельно. |
| [MikroTik RouterOS](https://help.mikrotik.com/docs/spaces/ROS/pages/84901929/Container) | Контейнеры на части устройств, отдельный сетевой интерфейс veth | Потребуется отдельная схема шлюза. Запуск контейнера сам по себе не даёт контроля над трафиком клиентов хоста. |
| [Teltonika RUTX11 / RutOS](https://wiki.teltonika-networks.com/view/RUTX11_Package_Manager) | Менеджер пакетов, локальная загрузка, проверка статуса подписи | Низкий приоритет. Проверить SDK и ограничения конкретной версии прошивки. |
| Штатные TP-Link, Xiaomi, Cudy, [Huawei AX3](https://consumer.huawei.com/ru/support/content/ru-ru15806375/), провайдерские ONT | Для нашего установщика не подтверждён совместимый доступ к системе | Не просить пароль от неподдерживаемой панели. Сохранить оборудование провайдера и использовать отдельный поддерживаемый шлюз для нужных устройств либо клиент на устройстве. |

### Первый тест на Keenetic или Netcraze

Для **Keenetic Sprinter** сначала сверьте индекс на наклейке и версию KeeneticOS. У [KN-3710 и KN-3711 разные процессоры](https://keenetic.com/en/compare/routers?diff=1&products=keenetic-sprinter%2Ckeenetic-sprinter-kn-3710).

- [KN-3710](https://storage.googleapis.com/docs.help.keenetic.com/cli/5.0/en/cli_manual_kn-3710.pdf#page=29) использует MIPS. Сборки Iolit для него пока нет.
- [KN-3711](https://keenetic.com/en/keenetic-sprinter) использует ARM. Сначала проверьте, есть ли в настройках OPKG и работает ли Entware. Если его нет, остановитесь на этом шаге. Поддержка модели в штатной прошивке пока не подтверждена.

1. Записать индекс модели, версию ОС и тип накопителя Entware. У [Hopper KN-3810 и KN-3811](https://keenetic.com/en/compare/routers?products=keenetic-hopper%2Ckeenetic-hopper-kn-3810) разные процессоры. В первую очередь интересны [Hopper KN-3811, Hero KN-1013 и Titan KN-1812](https://keenetic.com/en/compare/routers?products=keenetic-titan%2Ckeenetic-hero%2Ckeenetic-hopper). Это кандидаты на проверку. Для MIPS архива нет.
2. Убедиться, что Entware установлен и работает. Выбрать «Роутер → Keenetic / Netcraze» и проверить IP. По [инструкции Keenetic](https://support.keenetic.com/hero/kn-1013/en/20980-installing-the-entware-repository-on-a-usb-drive.html) для Entware используется порт 222 при установленном штатном сервере SSH или 22 без него. Нужен пароль root оболочки Entware. Не присылать пароль, ключи или ссылку с токеном.
3. Нажать «Подключиться и проверить». Если установка недоступна, сохранить текст причины и архитектуру. Проверяются свободное место в /opt, память, поддержка очередей, другая активная служба и [автозапуск rc.unslung](https://github.com/Entware/rtndev/blob/master/entware-opt/files/rc.unslung). На системах с неактивными модулями проверка может остановиться до установки. Загружать модули мастер не будет.
4. На тестовой сети с согласия владельца проверить установку, вход в панель, отключение и повторное включение обхода. Убедиться, что с клиентского устройства открываются сайты, работает видео и связь сохраняется после перезапуска роутера и переподключения к провайдеру. Движок следит за наличием своих цепочек iptables. Восстановление при [событиях NDMS](https://support.keenetic.com/hero/kn-1013/en/42407-opkg-component-description.html) и влияние аппаратного ускорения проверяются на железе.
5. Проверить удаление через мастер и сохранение настроек. Состояние хранится в `/opt/etc/iolit`. Если Entware находится на USB, накопитель должен оставаться подключённым.

### Проверка своего устройства

Владелец с доступом к обычной командной оболочке может запустить [скрипт инвентаризации](../scripts/router_capabilities.sh). Для нашей виртуальной машины команду выполняют из корня проекта на ПК.

```sh
ssh -p 2222 root@127.0.0.2 'sh -s' < scripts/router_capabilities.sh
```

Скрипт читает локальные признаки и свободное место. Он не выводит адреса сети, пароли, таблицы правил или список подключённых устройств. Для физического роутера отдельно записать модель, ревизию и версию ОС. Не вставлять скрипт в фирменную консоль NDMS. Значение `file_*=no` допускает встроенную в ядро функцию либо другой путь к модулям. Значение `active_*=yes` ещё не подтверждает прохождение пакетов. Вывод скрипта не является разрешением на установку.

Текущий [мастер](../crates/iolit-router/src/lib.rs) принимает только OpenWrt с архитектурой `aarch64` или `armv7l`. Нужны SSH с правами root, fw4, nft, opkg или apk и доступные модули для текущего ядра. [Установщик](../packaging/openwrt/install.sh) при необходимости запрашивает kmod-nft-queue. Для установки с откатом мастер резервирует две распакованные копии плюс 2 МиБ на диске. Для ОЗУ и /tmp ориентир — архив, распакованная копия и 32 МиБ запаса.

## Телевизоры, приставки и Smart TV

Smart TV — категория устройств. Для выбора версии нужны точная модель, ОС и её версия из раздела «Об устройстве». Внешняя приставка может работать под другой ОС, чем телевизор.

| Где смотреть | Возможность установки | Приоритет и проверка |
|---|---|---|
| Android TV / Google TV. Примеры — [Xiaomi TV A Pro 55 2025](https://www.mi.com/ru/product/xiaomi-tv-a-pro-55-2025/specs/), [TCL C635](https://www.tcl.com/ru/ru/tvs/c635), [каталог Haier](https://haieronline.ru/catalog/electronics/tvs/) | Отдельный APK для ТВ. [Требования Android TV](https://developer.android.com/training/tv/get-started/create) | Первый прототип. Один сетевой модуль для телефона, приставки и ТВ. Отдельная навигация с пульта. |
| [Яндекс ТВ Станция с YaOS](https://alice.yandex.ru/support/ru/tv/apps/tv-station) и [Салют ТВ](https://sberdevices.ru/help/tv/tv-apps/tv-apps-use/) | Производители документируют установку APK для указанных устройств | На каждой версии проверить системный диалог VPN, создание TUN, фоновые службы и работу после сна. Не полагаться на Google Play Services. |
| Lenovo | [Lenovo K91](https://news.lenovo.com/pressroom/press-releases/four-screens-are-better-than-one-with-lenovos-new-personal-cloud-vision/) и [ранние K-series](https://news.lenovo.com/pressroom/press-releases/lenovo-launches-innovative-smart-tv-across-china/) выпускались с Android 4.0 | Старые модели оставить за шлюзом. Другие Lenovo определять по ОС, API и ABI. Для устройства с Windows использовать десктопный клиент. |
| [Samsung Tizen](https://developer.samsung.com/smarttv/develop/getting-started/using-sdk/tv-device.html), [LG webOS](https://webostv.developer.lge.com/develop/getting-started/developer-mode-app), [Hisense VIDAA](https://www.vidaa.com/wp-content/uploads/2020/12/WebApp_Development_Guide_for_VIDAA.pdf#page=6) | Собственные платформы приложений. У LG режим разработчика ограничен по времени | Основной сценарий через роутер. В открытых SDK не подтверждён доступ к трафику других приложений. В перспективе — экран состояния роутера. |
| [Apple TV с tvOS 17 и новее](https://developer.apple.com/documentation/technotes/tn3134-network-extension-provider-deployment) | Доступно расширение Packet Tunnel без выбора отдельных приложений | Оставить за шлюзом. [Apple TN3120](https://developer.apple.com/documentation/technotes/tn3120-expected-use-cases-for-network-extension-packet-tunnel-providers) предусматривает отправку пакетов на удалённый сервер и исключает локальную фильтрацию через этот API. |
| [Roku TV и приставки Roku](https://developer.roku.com/dev/docs/scenegraph) | Собственная среда SceneGraph | Системный сетевой интерфейс для Iolit не подтверждён. Использовать роутер. |
| [Amazon Fire OS](https://developer.amazon.com/docs/fire-tv/fire-os-overview) и [Vega OS](https://developer.amazon.com/apps-and-games/blogs/2026/10/port-your-tv-app-to-react-native-with-adbt) | На Fire OS проверить Android-сборку. На новых устройствах возможна другая платформа Vega | Обязательно сверять поколение приставки. Для Vega основной путь через роутер. |

### Прототип Android без root

- Сначала проверить [VpnService](https://developer.android.com/develop/connectivity/vpn) на реальной приставке. Пользователь подтверждает доступ в системном диалоге. Активным может быть только один VPN на профиль. Предупредить о конфликте до подключения и обеспечить явную остановку.
- Нужен сетевой модуль для TUN в пользовательском пространстве. Linux-движок рассчитан на другой интерфейс ядра. Оценить повторное использование каталога настроек и логики проверок отдельно. Проверить ARM64 и 32-битные приложения на 64-битных процессорах.
- Сделать [навигацию с пульта](https://developer.android.com/training/tv/get-started/navigation?hl=en) с видимым фокусом, кнопкой «Назад» и доступной остановкой. Проверить запуск без сенсорного ввода, сон, смену Wi‑Fi и отзыв разрешения.
- До дистрибуции отдельно проверить [условия Google Play для VpnService](https://support.google.com/googleplay/android-developer/answer/12564964?hl=en). Возможность установки APK не гарантирует допуск в магазин.

## Когда считать устройство проверенным

Записать модель, ревизию, версию ОС, способ подключения и версию Iolit. Проверить чистую установку, обновление с сохранением списка сайтов и обоих состояний переключателя, отказ при ошибке, перезапуск и удаление. Для роутера добавить перезапуск фаервола, IPv4/IPv6, TCP и UDP, потери, доступность панели только из домашней сети и работу второго клиента.

На телевизоре сравнить воспроизведение одного и того же видео при выключенном и включённом Iolit. Зафиксировать время старта, перемотку, стабильность 1080p и 4K при доступной полосе, повтор после сна и работу других приложений. Если исходное соединение уже работало, отметить это отдельно. Четыре зелёные проверки в панели не доказывают эффект на воспроизведении.
