package com.codync.android.design

import org.junit.Assert.assertEquals
import org.junit.Test

class L10nTest {
    private val phrases = mapOf(
        "connected" to "на связи",
        "Settings" to "Настройки",
        "Routine" to "Рутина",
        "Created bot {bot}" to "Создан бот {bot}",
        "Routine · {name}" to "Рутина · {name}",
        "Message from {bot}: {message}" to "Сообщение от {bot}: {message}",
        "Last run {status}" to "Последний запуск: {status}",
        "{count} installed" to "Установлено: {count}",
        "You have {version}." to "У вас {version}.",
        "Codync {version} is available" to "Вышел Codync {version}",
        "Name" to "Имя",
        "Model" to "Модель",
        "Name: {name}" to "Имя: {name}",
        "Updated {bot}: {changes}" to "Изменения в {bot}: {changes}",
        "Instructions:\n{text}" to "Инструкции:\n{text}",
        "The agent failed: {error}" to "Сбой агента: {error}",
        "Not here: {reason}" to "Здесь нельзя: {reason}",
        "no Landlock, and {reason}" to "нет Landlock, и {reason}",
        "no {name} yet" to "пока нет {name}",
    )

    private fun ru(text: String) = translate(text, AppLanguage.Ru, false, phrases)

    @Test fun `bot, routine and message slots keep what the user wrote`() {
        assertEquals("Создан бот connected", ru("Created bot connected"))
        assertEquals("Рутина · Проверка почты", ru("Routine · Проверка почты"))
        assertEquals("Рутина · Settings", ru("Routine · Settings"))
        assertEquals("Сообщение от Reviewer: Settings", ru("Message from Reviewer: Settings"))
    }

    @Test fun `number slots only take numbers`() {
        assertEquals("Установлено: 3", ru("3 installed"))
        assertEquals("Error: the host service isn't installed", ru("Error: the host service isn't installed"))
    }

    @Test fun `version slots only take versions`() {
        assertEquals("Вышел Codync 2.47.0-dev", ru("Codync 2.47.0-dev is available"))
        assertEquals("You have reached your limit.", ru("You have reached your limit."))
    }

    @Test fun `app-owned slots still translate`() {
        assertEquals("Последний запуск: на связи", ru("Last run connected"))
    }

    @Test fun `a text of several lines is translated line by line, until a phrase of several takes what someone wrote`() {
        assertEquals("Имя: Reviewer\nНастройки\nИнструкции:\nName: the user\nSettings", ru("Name: Reviewer\nSettings\nInstructions:\nName: the user\nSettings"))
        // What no phrase has stays, such as a program's own output.
        assertEquals("Сбой агента: exit 1\nthread 'main' panicked", ru("The agent failed: exit 1\nthread 'main' panicked"))
        assertEquals("Рутина · News\nНастройки", ru("Routine · News\nSettings"))
        // A long text is an agent's: only its first lines are looked up.
        assertEquals(List(45) { if (it < 40) "Настройки" else "Settings" }, ru(List(45) { "Settings" }.joinToString("\n")).lines())
    }

    @Test fun `what fills a place of the app is translated too, a list item by item and a reason inside a reason`() {
        assertEquals("Изменения в Reviewer: Имя, Модель, Настройки", ru("Updated Reviewer: Name, Model, Settings"))
        assertEquals("Изменения в Reviewer: Name, Mika", ru("Updated Reviewer: Name, Mika"))
        assertEquals("Здесь нельзя: нет Landlock, и пока нет bubblewrap", ru("Not here: no Landlock, and no bubblewrap yet"))
    }

    @Test fun `host schedule sentences match their template`() {
        val italian = mapOf("Every day at {times} · {zone}" to "Ogni giorno alle {times} · {zone}")
        assertEquals("Ogni giorno alle 09:00, 18:00 · Europe/Rome",
            translate("Every day at 09:00, 18:00 · Europe/Rome", AppLanguage.It, false, italian))
    }
}
