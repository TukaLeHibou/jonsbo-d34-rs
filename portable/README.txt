Jonsbo D34 Mon RS - version portable / portable version / портативная версия
=============================================================================

FR
--
1. Décompresse le dossier où tu veux (par exemple D:\Outils\Jonsbo D34 Mon RS) et lance jonsbo-d34-rs.exe.
   Windows demande les droits administrateur : le pilote des capteurs en a besoin.
2. Si la température CPU affiche "--" et que la fenêtre indique « Pilote PawnIO absent », lance une fois
   PawnIO_setup.exe depuis ce dossier (l'installeur officiel signé du pilote).
3. Les réglages restent à côté de l'exe (settings.ini) tant que jonsbo-d34-rs.portable est dans le dossier.
   Supprime ce fichier pour les garder dans %APPDATA%\JonsboD34MonRS, comme la version installée.
4. « Démarrage auto » crée une tâche planifiée vers l'emplacement actuel de l'exe. Si tu déplaces le dossier,
   lance le programme une fois depuis le nouvel endroit : la tâche suit.

Désinstallation : « Quitter et décharger », couper « Démarrage auto », supprimer le dossier.
PawnIO se désinstalle à part (Paramètres > Applications) si plus rien ne s'en sert.

EN
--
1. Unpack anywhere and run jonsbo-d34-rs.exe (it asks for admin rights: the sensor driver needs them).
2. If the CPU temperature shows "--" and the window says "No PawnIO driver", run PawnIO_setup.exe
   from this folder once (the official signed driver setup).
3. Settings live next to the exe (settings.ini) while jonsbo-d34-rs.portable is in the folder.
   Delete that file to keep them in %APPDATA%\JonsboD34MonRS instead.
4. "Autostart" creates a Task Scheduler task for the exe's current location. If you move the folder,
   start the program from the new place once and the task follows.

Removal: "Quit and unload", turn off "Autostart", delete the folder.
PawnIO is removed separately (Settings > Apps) if nothing else needs it.

RU
--
1. Распакуйте папку куда угодно и запустите jonsbo-d34-rs.exe.
   Windows спросит права администратора: они нужны драйверу датчиков.
2. Если вместо температуры CPU видно "--", а в окне написано «Нет драйвера PawnIO», один раз
   запустите PawnIO_setup.exe из этой папки (официальный подписанный установщик драйвера).
3. Настройки хранятся рядом с exe (settings.ini), пока в папке лежит файл jonsbo-d34-rs.portable.
   Удалите его - и настройки будут в %APPDATA%\JonsboD34MonRS, как у установленной версии.
4. «Автозапуск» создаёт задачу в Планировщике на текущее место exe. Перенесли папку -
   просто запустите программу из нового места, задача обновится сама.

Удаление: «Выгрузить из памяти», выключить «Автозапуск», удалить папку.
PawnIO удаляется отдельно (Параметры > Приложения), если он больше не нужен.
