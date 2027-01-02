# Список изменений / Changelog

## Не выпущено / Unreleased

- **О новой версии сначала говорит большое окно**; строка над списком чатов появляется после «Не сейчас» и не показывается в настройках.
- **Показывается только версия**, без номера сборки.
- **Курсор в полях поиска** не налезает на подсказку.
- **Liquid Glass во всём интерфейсе, как в macOS:** стеклянные панели со светлой кромкой при любой теме, сообщения уходят под поле ввода. Выключается в «Кастомизации». Прежняя цветная тема Liquid Glass теперь называется Ciel; при ней стекло включено всегда.
- **Группы с темами открываются сразу на вкладке «Все»:** вся переписка одной лентой с названиями тем, список тем — кнопкой слева от вкладок.
- **Щелчок по уже открытому чату** плавно прокручивает вниз, к последним сообщениям.
- **Liquid Glass больше не тормозит без видеокарты** (в виртуалке): фон окна рисуется один раз, а не в каждом кадре.
- **Обновление без окна установщика:** в карточке видна полоска загрузки, дальше программа сама закрывается и открывается в новой версии. Если обновиться не удалось, об этом скажет сообщение, а прежняя версия откроется снова.
- **Самолётики в окне «Что нового»** того же цвета, что и выбранный значок программы.
- **Темы как в Telegram:** карточки «Классика», «День», «Синяя», «Ночь», «Чёрная» и свой цвет акцента (или из Windows) в «Кастомизации».
- **Темы Telegram Desktop** (`.tdesktop-theme`, `.tdesktop-palette`): из файла, из чата или по ссылке `t.me/addtheme`.
- **Liquid Glass из CielMusic** с 13 цветами: полупрозрачные панели над цветным фоном.
- **Уведомления как в Telegram Desktop:** под курсором в окошке появляется «Ответить» с полем ввода, при двух и больше — «Скрыть все», лишние ждут в очереди. После первого движения мышью окошко ждёт три секунды и тает четыре, а после наведения тает сразу. Правая кнопка закрывает одно окошко.
- **Окно «Что нового»** открывается один раз после обновления, с анимацией: значок прилетает самолётиком, вокруг летают бумажные самолётики, а у новостей появляются галочки «прочитано».
- **12 значков программы на выбор**, тех же цветов, что в CielMusic, в «Кастомизации». Значок меняется сразу, в том числе у закреплённой на панели задач программы и на ярлыках. Прежний выбор из восьми цветов сбрасывается на обычный.
- **Видно, какая сборка открыта:** версия и номер сборки стоят на экране без открытого чата, под разделами настроек и на экране входа.
- **О новой версии напоминает строка над списком чатов** вместо окошка поверх переписки; проверка идёт раз в час, ставится обновление по-прежнему только после нажатия.
- **Поиск по настройкам:** поле над разделами ищет параметры и страницы на русском и английском; нажатие открывает нужное место и подсвечивает строку.
- **Звук сообщения на выбор:** 15 звуков из Ubuntu Touch и Ubuntu или свои файлы и целые папки (в том числе звуки с Mac), с прослушиванием — в «Уведомлениях».
- **Программа теперь называется CielGram** в окне, трее, уведомлениях и текстах.
- **Установщик ставит CielGram в папку с его данными**, а сама папка теперь `%APPDATA%\CielGram`. Прежняя папка переименовывается целиком, вход и настройки остаются.
- **Светлая тема:** выбирается в «Кастомизации», там же «Как в Windows». Фото, видео и истории по-прежнему открываются на тёмном.
- **Вкладка «Звонки»:** история звонков со всеми и отдельно пропущенные, перезвонить можно кнопкой в строке.
- **Обрезка, поворот и рисование** на фото прямо в окне отправки.
- **Чат в отдельном окне** и **предпросмотр** без отметки о прочтении: оба пункта в меню чата.
- **Картинка в картинке:** видео можно вынести в маленькое окно поверх остальных (кнопка в просмотре или клавиша P).
- **Секретные чаты:** начать можно из меню чата, предложенный чат открывается только после «Принять». Сквозное шифрование с регулярной сменой ключа, картинка ключа для сверки, исчезающие сообщения, фото, файлы до 200 МБ, голосовые и видеосообщения. Удалённое и истёкшее пропадает у обоих на самом деле, в уведомлениях текста нет. Пересылки, правки, реакций и отправки стикеров в них нет.
- **Голосовые чаты групп:** плашка под шапкой, отдельное окно с участниками, их камерами и экранами, громкость каждого, поднятая рука; администратор может начать чат, заглушить участника и закончить для всех. Вход всегда с вопросом и с выключенным микрофоном. Большие трансляции пока не воспроизводятся.
- **Видеозвонки:** видео в обе стороны в отдельном окне, камеру можно включить и выключить посреди разговора и выбрать в настройках звонка. Сама камера не включается никогда.
- **Запись видеосообщений:** «Видеосообщение» в меню скрепки или правой кнопкой по микрофону, до минуты.
- **Списки задач** видны в переписке, задачи можно отмечать, а свои списки создавать и менять. Отметки и создание Telegram разрешает только с Premium.
- **Контакты, места и кубики в переписке:** контакт — карточка с кнопками, место — карта, кубик, дартс и автомат показывают выпавшее. Из меню скрепки можно отправить контакт или геопозицию: свою, по координатам или заведение рядом.
- **Контакты:** добавить, переименовать и удалить можно из профиля и списка контактов; над перепиской с незнакомцем есть «Добавить», «Заблокировать» и «Спам»; в профиле видны общие группы.
- **Спойлер и «на один просмотр»** для фото и видео: закрытые фото открываются щелчком, исчезающие показываются один раз; при отправке это выбирается в меню окна.
- **Все закреплённые сообщения** списком по значку булавки, с кнопкой «Открепить все».
- В меню сообщения: кто прочитал и кто какую реакцию поставил (в группах) и «Копировать ссылку».
- **Боты прямо в поле ввода** («@gif котик»), поиск во вкладке GIF и стикеры к набранному эмодзи (выключаются в настройках чатов).
- **Уведомления настраиваются как в Telegram:** отдельно для личных чатов, групп и каналов, с исключениями, звуками, текстом и реакциями; эти настройки общие с телефоном. Можно выключить звук одной темы, выбрать место, число и громкость окошек, а также что считать на значке.
- **Режим призрака по частям:** прочтение, истории, «в сети», «печатает…» и выход из сети включаются отдельно, любую часть можно запереть замком; настройки общие или свои у каждого аккаунта.
- **Фильтры сообщений** по словам и шаблонам, скрытие отдельных людей, перенос фильтров из AyuGram.
- Меню сообщения, кнопки поля ввода, общее меню и меню трея настраиваются. Новое: повторить сообщение, скрыть у себя, сообщения автора, подробности.
- Переводчик на выбор (Telegram, Google, Яндекс), вопрос перед отправкой стикера, GIF или голосового, предупреждение о ссылке, спрятанной под чужой подписью, и новые настройки вида.
- **Новые разделы настроек «Чаты» и «Папки»:** отправка по Enter или Ctrl+Enter, смайлики в эмодзи, быстрая реакция, поведение архива; папки можно создавать, менять, переставлять и брать из рекомендованных.
- **Данные и память:** папка загрузок, вопрос, куда сохранять, автозагрузка отдельно по видам чатов, размер и срок хранения кэша, его очистка.
- **Безопасность:** код-пароль на программу с автоблокировкой (Ctrl+L), облачный пароль, автоудаление сообщений, сайты со входом через Telegram, срок хранения аккаунта. Код-пароль закрывает окно, но файлы на диске не шифрует.
- Запуск вместе с Windows, запуск в трее, открытие ссылок `tg://`, заголовок окна, отключение анимаций и сброс настроек.
- Поле ввода растёт на несколько строк, Shift+Enter переносит строку.
- Подпись к файлам пишется так же, как сообщение: Enter отправляет, работают оформление, подсказки и меню. После вставки длинного текста поле прокручивается к курсору.
- Выбор значка программы и снимок сообщения картинкой из его меню.
- **Живой отклик на мышь:** подсветка под курсором мягко проявляется и гаснет, кнопки, строки и значки плавно нажимаются. При выключенных в Windows «эффектах анимации» всё, как и раньше, меняется сразу.
- **Вид ближе к Telegram для macOS:** переписка проходит под плавающей шапкой и мягко гаснет у краёв, а не обрывается.
- **Группы с темами:** новый список тем со значками, временем и счётчиками; в открытой теме под шапкой есть вкладки, чтобы сразу перейти в другую.
- Стикеры в панели загружаются быстрее: они не ждут фото из чатов, первыми идут видимые, а после сбоя загрузка повторяется.
- **Боты с мини-приложением:** кнопка «Открыть» прямо в списке чатов.
- **Ссылки `t.me`** на людей, группы, каналы, сообщения, ботов и номера телефонов открываются в программе во всех видах; кнопки ботов с такими ссылками тоже.
- **Видео в переписке** выглядит как фото: без рамки, со скруглёнными углами и временем поверх кадра. Вместо мутной миниатюры показывается обложка или первый кадр.
- У комментариев к постам и в больших группах видны фото профиля всех авторов, в том числе каналов.
- Время на стикерах стоит в их углу, у голосовых показывается только длительность, стикеры в панели помещаются в свои столбцы.
- В профиле человека есть кнопка звонка, в комментариях к посту — круглая кнопка «назад».
- На экране входа кнопка возврата к другому аккаунту больше не закрывает кнопки окна.
- **Избранные стикеры и сохранённые GIF:** отдельные разделы в панели, добавить можно из меню сообщения.
- Чаты, в которые вы вступили или из которых вышли на другом устройстве, меняются в списке сразу, без перезапуска.
- Сообщения, отправленные без звука, приходят без звука; настройка «не показывать текст» в уведомлениях соблюдается.
- Ссылки без `https://`, ссылки `tg://` и ссылки на сообщения в закрытых группах открываются по щелчку; карточка ссылки ведёт туда же, куда и сама ссылка.
- Фото и стикеры, которые не загрузились с первого раза, загружаются снова.
- При правке сообщения не теряются кастомные эмодзи, а у запланированного — оформление.
- Скачанные программы и скрипты не запускаются щелчком, а показываются в папке.
- Слишком большие и вытянутые картинки отправляются файлом.
- Значок в трее возвращается после перезапуска Проводника, развёрнутое окно остаётся развёрнутым.
- **You can see which build is open:** the version and build number are on the screen with no chat open, under the settings sections and on the sign-in screen.
- **A line above the chat list tells you about a new version** instead of a card over the chat; the check runs once an hour, and an update is still installed only after you click.
- **A light theme:** pick it in Customization, where “As in Windows” is too. Photos, videos and stories still open on dark.
- **A Calls tab:** call history with everyone and missed calls on their own, with a button to call back in every row.
- **Crop, rotate and draw** on photos right in the send window.
- **A chat in its own window** and a **preview** that does not mark it as read: both are in the chat menu.
- **Picture in picture:** a video can move to a small window on top of the others (a button in the viewer or the P key).
- **Secret chats:** start one from the chat menu; an offered chat opens only after you press “Accept”. End-to-end encryption with regular key changes, a key picture to compare, self-destructing messages, photos, files up to 200 MB, voice and video messages. Deleted and expired messages really disappear for both sides, and notifications never show the text. There is no forwarding, editing, reactions or sending of stickers in them.
- **Voice chats in groups:** a bar under the header, a window with the participants, their cameras and screens, a volume for each and a raised hand; admins can start a chat, mute people and end it for everyone. Joining always asks first and starts muted. Large broadcasts cannot be played yet.
- **Video calls:** video both ways in a window of its own; the camera can be switched on and off during the call and picked in the call settings. It never turns on by itself.
- **Recording video messages:** Video message in the paperclip menu or a right click on the microphone, up to a minute.
- **Checklists** show up in chats; tasks can be ticked off, and your own lists created and edited. Telegram allows ticking and creating only with Premium.
- **Contacts, places and dice in chats:** a contact is a card with buttons, a place is a map, and dice, darts and slots show the result. The paperclip menu sends a contact or a location: your own, by coordinates or a place nearby.
- **Contacts:** add, rename and delete them from the profile and the contact list; a chat with a stranger has Add, Block and Spam at the top; profiles list the groups in common.
- **Spoilers and view-once** for photos and videos: a hidden photo opens with a click, a view-once one is shown a single time; the menu of the send window turns them on.
- **All pinned messages** as a list behind the pin icon, with an Unpin all button.
- In the message menu: who has read a message and who reacted (in groups), and Copy link.
- **Bots right in the message field** (“@gif cat”), search in the GIF tab, and stickers for the emoji you type (can be turned off in the chat settings).
- **Notifications are set up as in Telegram:** separately for private chats, groups and channels, with exceptions, sounds, previews and reactions, shared with the phone. A single topic can be muted; the place, number and volume of the popups and what the badge counts can be chosen.
- **Ghost mode in parts:** reading, stories, online, typing and going offline have their own switches, any of them can be locked, and accounts can share the settings or have their own.
- **Message filters** by words and patterns, hiding single people, import of AyuGram filters.
- The message menu, input buttons, main menu and tray menu can be set up. New: repeat a message, hide it here, messages of the author, details.
- A choice of translator (Telegram, Google, Yandex), a question before sending a sticker, GIF or voice message, a warning about a link hidden under another address, and new look options.
- **New settings sections, Chats and Folders:** send with Enter or Ctrl+Enter, smileys to emoji, quick reaction, archive behaviour; folders can be created, edited, reordered and added from the recommended ones.
- **Data and storage:** download folder, asking where to save, auto-download for each kind of chat, cache size and age limits, clearing the cache.
- **Security:** a passcode with auto-lock (Ctrl+L), cloud password, auto-delete, websites signed in with Telegram, account lifetime. The passcode locks the window but does not encrypt files on the disk.
- Start with Windows, start in the tray, opening `tg://` links, window title, turning animations off and resetting the settings.
- The input field grows to several lines, Shift+Enter starts a new one.
- A choice of program icons, and saving a message as a picture from its menu.
- **Closer to Telegram for macOS:** the chat scrolls under the floating header and fades at the edges instead of being cut off.
- **Groups with topics:** a new topic list with icons, times and counters; an open topic has tabs under the header to jump to another one.
- Stickers in the panel load faster: they no longer wait for photos from chats, visible ones go first, and a failed download is repeated.
- **Bots with a mini app:** an Open button right in the chat list.
- **`t.me` links** to people, groups, channels, messages, bots and phone numbers open in the program in all their forms, and so do bot buttons with such links.
- **Videos in chats** look like photos: no frame, rounded corners and the time over the picture. The cover or the first frame replaces the blurry thumbnail.
- Post comments and large groups show the profile photos of all authors, channels included.
- The time sits in the corner of stickers, voice messages show only their length, and stickers in the panel fit their columns.
- A person's profile has a call button, and post comments have a round back button.
- On the sign-in screen the button back to another account no longer covers the window buttons.
- **Favourite stickers and saved GIFs:** their own sections in the panel; add them from the message menu.
- Chats you join or leave on another device change in the list at once, without a restart.
- Messages sent silently arrive silently; the setting that hides text in notifications is respected.
- Links without `https://`, `tg://` links and links to messages in private groups open on click; a link card leads to the same place as the link.
- Photos and stickers that failed to load are loaded again.
- Editing a message keeps custom emoji, and editing a scheduled one keeps its formatting.
- Downloaded programs and scripts are shown in their folder instead of being started by a click.
- Pictures that are too large or too long are sent as files.
- The tray icon returns after Explorer restarts, and a maximised window stays maximised.

## 0.2.1

- Программа ставится в `%LOCALAPPDATA%\Programs\cielgram`. Уже установленная 0.2.0 переезжает туда из `cielgram-rs` при обновлении; вход, настройки и сообщения остаются.
- Вкладка «Оформление» объединена с «Кастомизацией».
- **Кружки** (видеосообщения) показываются круглыми и играют прямо в переписке; часть из них больше не выглядит как аудиофайл video.mp4.
- CielGram теперь учитывает общее отключение уведомлений в Telegram для личных чатов, групп и каналов.
- The program is installed to `%LOCALAPPDATA%\Programs\cielgram`. An installed 0.2.0 moves there from `cielgram-rs` when updated; your login, settings and messages stay.
- The Appearance section is merged into Customisation.
- Video messages are round and play in the chat; some no longer show as an audio file called video.mp4.
- CielGram now follows the Telegram setting that turns notifications off for all private chats, groups or channels.

## 0.2.0

### Новое
- **Установщик и обновления.** Ставится без прав администратора; установленная копия сама предлагает новые версии. Портативный zip остаётся.
- **Все чаты**, а не только первые сто; закрепление, выключение звука на час или день, отметки упоминаний, счётчики на папках и на значке в трее.
- **Поиск** по сообщениям во всех чатах и по людям, группам и каналам всего Telegram.
- Чат открывается на **первом непрочитанном**; черновики общие с другими устройствами.
- **Комментарии** под постами каналов, просмотры и подписи постов, фото и имена авторов в группах, даты в истории.
- **Реакции:** все, что разрешает чат, включая кастомные.
- **Ссылки** на приглашения, наборы стикеров и публичные `t.me` открываются в программе, вступление всегда с вопросом.
- «Избранное», клавиши как в Telegram Desktop, клик по уведомлению открывает чат.
- **Связь:** видно состояние подключения; написанное без сети ждёт и уходит один раз, перед закрытием с неотправленным программа спросит.
- **Ответ с цитатой** на часть сообщения.
- **Голосовые** на скорости 1,5× и 2×, следующее включается само.
- Отправка файлов показывает **прогресс**, её можно отменить.
- **Вход:** ошибки написаны понятными словами, опечатка в пароле не сбрасывает шаг, номер можно сменить.
- **Несколько аккаунтов** с переключением в настройках; неоткрытые тоже сообщают о новых сообщениях и звонках.
- **Видео играет, пока скачивается**, кнопка «другой плеер» убрана.
- **Свои уведомления** в углу экрана, как в Telegram, вместо уведомлений Windows.
- **Посты каналов** и шапки ответов выглядят как в Telegram, с миниатюрами; миниатюра есть и в закреплённом сообщении.
- Чат **«Ответы»** работает: видно группу и есть «Показать в чате».
- **Настройка вида:** тон окна, фон чата, плотность списка, хвостик сообщений.
- **Закреплённые чаты** отмечены в общем списке, архиве и папках.
- Более плавные анимации.
- **Голосовые звонки** один на один.
- **Архив чатов:** строка «Архив чатов» в списке, убрать туда и вернуть можно из меню.
- **Удалённые и изменённые сообщения** (если включить их сохранение): список удалённых в чате и история изменений.
- Новый вид голосовых сообщений и звонков.
- **Окно чата** переделано по образцу Telegram для macOS: шапка с закрепом в один ряд, пузыри с хвостиком, ответ внутри поля ввода, панель эмодзи и стикеров справа, выделение сообщений и окно отправки файлов.
- **Стикеры** крупнее и без пузыря, как в Telegram, время рядом в плашке.
- **Новый значок** программы, установщика и ярлыков.
- **Истории:** просмотр, ответы, реакции, публикация своих.
- **Боты и мини-приложения**, опросы и викторины.
- Запись голосовых, просмотр фото, анимированные стикеры, кастомные эмодзи, GIF, альбомы.
- Создание и настройка групп и каналов, темы, админы и права.
- Вход по QR, редактирование профиля, активные устройства, приватность и чёрный список.
- Экспорт чата в HTML и JSON, отправка без звука и по расписанию, перевод, фильтры сообщений.
- Прокси SOCKS5 и MTProxy.
- Новый вид в духе macOS, плавная анимация, быстрый запуск на больших аккаунтах.

### Исправлено
- Пересланные сообщения, стикеры и опросы больше не предлагают «Изменить».

### Приватность
- Кэш фото, видео, голосовых и переписок лежит на диске зашифрованным.
- Режим стримера не меняет ничего на вашем экране: он только прячет окна программы от демонстрации экрана, записи и снимков.
- Режим призрака, режим стримера и сохранение удалённых сообщений выключены, пока вы их не включите.

### Чего пока нет
Видеозвонков и групповых звонков, оплаты и функций Premium.

### In English
- **Installer and in-app updates**; the portable zip stays.
- All chats load (not only the first hundred); pinning, timed mute, mention marks, unread counters on folders and the tray icon.
- Search in messages of all chats and across Telegram; chats open at the first unread message; drafts sync with your other devices.
- Comments under channel posts, post views and signatures, authors in groups, dates in history.
- Every reaction the chat allows, custom emoji included.
- Invitation, sticker set and public `t.me` links open in the app, and joining always asks first.
- Saved Messages, Telegram Desktop shortcuts, notifications that open their chat.
- Connection state is shown; text written offline waits and is sent once, and closing with unsent messages asks first.
- Reply with a quoted part of a message.
- Voice messages at 1.5x and 2x, with the next one starting by itself.
- File uploads show progress and can be cancelled.
- Clearer sign-in errors; a mistyped password keeps you on the step, and the number can be changed.
- Archived chats, with moving a chat there and back.
- Deleted messages and edit history can be viewed, if you turned on keeping them.
- A new look for voice messages and calls, and a new program icon.
- Forwarded messages, stickers and polls no longer offer Edit.
- Several accounts, switched from settings; the ones not open still report new messages and calls.
- Videos play while they download.
- Telegram-style popup notifications instead of Windows ones.
- Channel posts and reply headers look like in Telegram, with thumbnails.
- The Replies chat works, with View in chat.
- Customisation: window tone, chat background, list density, message tail.
- Pinned chats are marked as pinned; smoother animations.
- Streamer mode only hides the windows from screen sharing and recordings.
- One-to-one voice calls; stories; bots and mini apps; polls and quizzes.
- Voice recording, photo viewer, animated stickers, custom emoji, GIFs, albums.
- Creating and managing groups and channels, topics, admins and permissions.
- QR sign-in, profile editing, devices, privacy and blocked users.
- Chat export, silent and scheduled messages, translation, filters, SOCKS5 and MTProxy.
- A macOS-like look, smoother motion, faster start on large accounts.
- Cached media and chats are encrypted on disk.
- Not yet: video and group calls, payments and Premium features.

## 0.1.0
Первый выпуск. / First release.
