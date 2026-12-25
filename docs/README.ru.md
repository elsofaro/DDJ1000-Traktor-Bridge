# Быстрый запуск DDJ-1000 Bridge 1.1

Приложение для macOS, Traktor Pro 3.11.1 и 4.5.0 (не DDJ-1000SRT). Python и FFmpeg не нужны.

1. Распакуйте архив целиком. В одной папке должны быть DDJ-1000 Bridge.app и две папки Traktor 3 Pro / Traktor 4 Pro.
2. Подключите DDJ-1000 по USB, установите официальный аудиодрайвер при необходимости, остановите ранее запущенный мост.
3. Откройте приложение, выберите версию Traktor. Нажмите Check QML. Если требуется установка, закройте Traktor, нажмите Install QML и подтвердите системный диалог. Исходный QML будет сохранён в резервной копии.
4. Нажмите Start Bridge и Open Traktor. В Preferences → Controller Manager → Add → Pre-mapped → Traktor Kontrol → D2 добавьте служебное устройство D2, если его нет. Физический D2 не нужен; MIDI-порты ему не назначайте.
5. Импортируйте TSI нужной версии. Обе записи DDJ-1000 Native V1.1 и Beat FX V1.1 должны иметь In-Port и Out-Port DDJ-1000. Старые конфликтующие DDJ-маппинги отключите, остальные контроллеры не трогайте.
6. Audio Setup: DDJ-1000. Output Routing: Internal, Master L/R Out 0/1 (каналы 1/2), Monitor L/R Out 2/3 (каналы 3/4), Mono выключен. Для внутренней записи Mix Recorder: Internal; Output Record не нужен.
7. Включите 4 FX Units. Сверьте порядок эффектов в Preferences → Effects (см. mappings/FX-configuration.md). Mixer FX: Dual Delay, Crush, Noise в слотах 1/2/3.
8. Проверьте индикаторы QML, HID и получения данных в приложении, затем загрузите трек. Для завершения Stop Bridge.

Сборка универсальная (Apple Silicon и Intel, Intel проверен через Rosetta). Без официальной связи с AlphaTheta или Native Instruments. Адаптация для Windows и Pattern Player пока не включена.

## Поддержка проекта

Если проект оказался полезен, можно поддержать его развитие на Boosty. Поддержка добровольная.

<a href="https://boosty.to/elsofaro"><img src="boosty-logo.svg" alt="Поддержать проект на Boosty" width="162"></a>

[boosty.to/elsofaro](https://boosty.to/elsofaro)
