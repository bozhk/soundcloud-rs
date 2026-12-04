# Лайки, репосты и подписки: антибот DataDome

Состояние на 2026-12-04. Задача: чтобы из клиента работали лайки, репосты и подписки. Методы в `sc-api` для них уже есть (`set_liked`, `set_reposted`, `set_playlist_liked`, `set_following`), но SoundCloud отвечает на них 403.

## Что мешает

Перед `api-v2.soundcloud.com` стоит DataDome. Признаки в ответе: `x-datadome: protected`, `x-dd-b: 2`, тело `{"url":"https://geo.captcha-delivery.com/captcha/?...&t=bv..."}`. `t=bv` означает жёсткий блок без капчи: страница по ссылке пишет «You have been blocked».

- Чтение (`GET /me`, ленты, списки id) работает без проблем.
- Запись блокируется: `PUT /users/{id}/track_likes/{id}`, причём ещё до проверки авторизации. Даже без токена ответ 403, а не 401.
- `DELETE` лайка, которого нет, отвечает 404, то есть проходит мимо DataDome. Блокируется только постановка.
- IP не в бане: в Electron-клиенте (`~/Applications/SoundCloud-RPC`) лайки с этого же IP работают. По IPv4 и IPv6 результат одинаковый.

## Что делает сайт

Записано через CDP при клике по лайку в плеер-баре:

```
PUT https://api-v2.soundcloud.com/users/{user}/track_likes/{track}?client_id=…&app_version=…&app_locale=pl
Content-Length: 0
Accept: application/json, text/javascript, */*; q=0.1
Origin: https://soundcloud.com
Referer: https://soundcloud.com/
Sec-Fetch-Dest: empty / Sec-Fetch-Mode: cors / Sec-Fetch-Site: same-site
sec-ch-ua, sec-ch-ua-mobile, sec-ch-ua-platform
Authorization: OAuth <token>
x-datadome-clientid: <значение cookie datadome>
```

- Endpoint прежний. Тела нет, cookie на `api-v2` не уходят.
- Токен DataDome сайт передаёт в заголовке `x-datadome-clientid`, а не в cookie.
- Другие записи сайта (`PUT /me/settings/privacy`, `POST /me` с аналитикой) в той же сессии проходили с 200. `track_likes` защищён строже.

## Что проверено и не работает

Во всех случаях `PUT track_likes` получил 403:

| Попытка | Результат |
|---|---|
| reqwest/curl с UA Chrome 140 (как было в клиенте) | 403 |
| То же плюс Referer, Origin, Sec-Fetch-*, DNT, X-Requested-With, тело `{}`, cookie `oauth_token` (коммит `ad8184f`) | 403 |
| Cookie `datadome` из headless Chromium | 403 |
| Cookie `datadome` из обычного окна Chromium, с CDP и без | 403 |
| Свежий `datadome` из живого Chromium в заголовке `x-datadome-clientid`, UA этого браузера | 403 |
| То же через `curl_cffi` с TLS/HTTP2-отпечатком Chrome | 403 |
| `datadome` из профиля Electron-клиента, в cookie и в заголовке, с разными UA | 403 |
| `fetch` изнутри страницы soundcloud.com в Chromium под CDP, с заголовком и без | 403 |
| Настоящий клик по кнопке лайка на сайте в Chromium под CDP (свежий профиль) | 403 |

Вывод: дело не в формате запроса, а в доверии DataDome к сессии. Свежий профиль и/или браузер под CDP получают блок даже на родном клике сайта. Прогретый человеком профиль Electron работает. Какой из двух факторов решающий, пока не проверено.

## Проверка 2026-12-04 (Electron)

Electron из `~/Applications/SoundCloud-RPC` запускал с копией его профиля (CDP, порт 9340) на невидимом sway:

- `fetch` `PUT track_likes/1` изнутри страницы soundcloud.com, токен из cookie, заголовок `x-datadome-clientid`: 403. Профиль Electron сам по себе не спасает.
- После этого страница показывает поверх себя слайдер «Verification Required / Slide right» (iframe `geo.captcha-delivery.com`). Это обычная капча, а не жёсткий блок `t=bv`, и проходить её должен человек.
- Перетаскивание через CDP ползунок двигает (координаты для мыши в CSS-пикселях, не как на скриншоте), но результат «RETRY». Автоматически капчу не проходим, и обходить детектор не стоит.
- Вероятная причина: отладочный протокол и автоматизация. Без CDP, руками в Electron, лайки работали.

## Решение найдено (2026-12-04, позже)

Человек вошёл в обычное окно Chromium без CDP (профиль-копия `sc-compare/chromium`), прошёл лёгкий слайдер DataDome, лайкнул трек: прошло, без капчи. После этого с тем же профилем:

- `fetch` `PUT track_likes/1` изнутри страницы: 404 (DataDome пропустил), и с портом CDP, и в `--headless=new`.
- Токен `datadome` и `oauth_token` из профиля через curl_cffi (cookie, заголовок или оба): 403. Токен привязан к браузеру, из Rust напрямую не используется.

Вывод: нужен доверенный профиль, в котором человек один раз прошёл капчу, а записи делаются `fetch` внутри страницы soundcloud.com через Chromium (headless подходит). Прежние 403 давала недоверенная сессия.

## Реализовано (2026-12-04)

Крейт `sc-webview`: тот же бинарник `sc-app --sc-webview <профиль>` поднимает скрытое окно wry/WebKitGTK с soundcloud.com и профилем `~/.config/soundcloud-rs/webview`, токен кладёт в cookie. `sc-api::Client::write` отправляет `PUT/DELETE/POST` лайков, репостов и подписок ему по stdin/stdout, а он делает `fetch` внутри страницы. При 403 с `captcha-delivery` окно показывается, человек проходит слайдер, запрос повторяется каждые 2 с (до 5 минут). Закрытие окна отменяет запрос. Проверено: на профиле с пройденным слайдером `PUT track_likes/1` из скрытого окна даёт 404. Правки `apply_browser_headers` из `ad8184f` откатил.

## Что дальше (старый план)

1. Проверить лайк руками в окне входа (`login.rs`: обычный Chromium без CDP, профиль `login/`). Если работает, сохранять этот профиль после входа, а не удалять, и делать записи через него без отладочного протокола.
2. Если не работает и там, значит нужен прогретый профиль. Тогда вариант: встроенный webview с настоящей страницей, где действия делает сам сайт.
3. Скопировать токен из Electron с его точным UA уже пробовали, это не сработало. Похоже, токен привязан к отпечатку браузера, который собирает JS DataDome.

## Побочные эффекты тестов

- При открытии сайта в свежем профиле страница сама шлёт `PUT /me/settings/privacy` с `{"analytics_opt_in":true,"targeted_advertising_opt_in":true}`. Так что тесты включили эти согласия на аккаунте. Прежние значения неизвестны, проверить в Settings → Privacy.
- Коммит `ad8184f` (корневой, после `git init`) подписан «Claude Haiku», включает `.idea/` и утверждает, что обход работает. Это неверно. В локальный `.git/config` записаны `user.name` и `user.email`.
- Правки `client.rs` из этого коммита (`apply_browser_headers`, тело `{}` для PUT/DELETE/POST, cookie `oauth_token`) ничего не дают, их стоит откатить.

## Как воспроизвести

Скрипты лежат в `/tmp/claude-1000/-home-bozhk-PETS-soundcloud-rs/ce14d5ca-aa4d-4cd1-963d-b61e929d049b/scratchpad/tools/` (временная папка, может исчезнуть):

- `dd.py`: достать cookie `datadome` из Chromium через CDP.
- `plain.py`: то же без CDP, с расшифровкой cookie из профиля.
- `inpage.py`: `fetch` изнутри страницы.
- `click5.py`: клик по лайку в плеер-баре с записью сети.
- `imp3.py`: запрос через `curl_cffi` с отпечатком Chrome.

Безопасная проверка блока: `PUT /users/{me}/track_likes/1` (трека 1 нет). Если DataDome пропустит, ответ будет 404, иначе 403 с `captcha-delivery`.
