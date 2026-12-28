package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SignInLinkTest {
    @Test fun plainLinkOnItsOwnLine() {
        val out = "Browser didn't open? Use the url below to sign in:\r\n\r\nhttps://claude.ai/oauth/authorize?code=true&state=abc\r\n\r\nPaste code here if prompted > "
        assertEquals("https://claude.ai/oauth/authorize?code=true&state=abc", SignInLink.find(out))
    }

    @Test fun linkBrokenOverLinesIsJoined() {
        val out = "Open this:\nhttps://example.com/oauth?client=12\n3456&scope=a%20b\n\nPaste code here > "
        assertEquals("https://example.com/oauth?client=123456&scope=a%20b", SignInLink.find(out))
    }

    @Test fun colorsAndHyperlinksAreRead() {
        val colored = "\u001B[1mVisit\u001B[0m \u001B[36mhttps://github.com/login/device\u001B[39m and enter ABCD-1234"
        assertEquals("https://github.com/login/device", SignInLink.find(colored))
        val marked = "\u001B]8;;https://auth.example.com/long?x=1\u0007click here\u001B]8;;\u0007"
        assertEquals("https://auth.example.com/long?x=1", SignInLink.find(marked))
    }

    @Test fun theLastLinkWinsAndNoneIsNull() {
        assertEquals("https://new.example.com/b", SignInLink.find("https://old.example.com/a\nnow https://new.example.com/b ok"))
        assertNull(SignInLink.find("Installing… done"))
    }
}
