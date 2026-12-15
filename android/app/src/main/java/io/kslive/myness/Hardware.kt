package io.kslive.myness

import android.view.KeyEvent

const val SHIFT = 1 shl 17
const val CTRL = 1 shl 18
const val OPTION = 1 shl 19
const val CMD = 1 shl 20

private val appleLetters = intArrayOf(0,11,8,2,14,3,5,4,34,38,40,37,46,45,31,35,12,15,1,17,32,9,13,7,16,6)
private val appleNumbers = intArrayOf(29,18,19,20,21,23,22,26,28,25)
private val appleFns = intArrayOf(122,120,99,118,96,97,98,100,101,109,103,111)

fun appleCode(k: Int) = when(k) {
    in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> appleLetters[k-KeyEvent.KEYCODE_A]
    in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> appleNumbers[k-KeyEvent.KEYCODE_0]
    in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> appleFns[k-KeyEvent.KEYCODE_F1]
    KeyEvent.KEYCODE_DPAD_LEFT -> 123
    KeyEvent.KEYCODE_DPAD_RIGHT -> 124
    KeyEvent.KEYCODE_DPAD_DOWN -> 125
    KeyEvent.KEYCODE_DPAD_UP -> 126
    KeyEvent.KEYCODE_DEL -> 51
    KeyEvent.KEYCODE_FORWARD_DEL -> 117
    KeyEvent.KEYCODE_TAB -> 48
    KeyEvent.KEYCODE_ENTER,KeyEvent.KEYCODE_NUMPAD_ENTER -> 36
    KeyEvent.KEYCODE_ESCAPE -> 53
    KeyEvent.KEYCODE_SPACE -> 49
    KeyEvent.KEYCODE_SHIFT_LEFT -> 56
    KeyEvent.KEYCODE_SHIFT_RIGHT -> 60
    KeyEvent.KEYCODE_CTRL_LEFT -> 59
    KeyEvent.KEYCODE_CTRL_RIGHT -> 62
    KeyEvent.KEYCODE_ALT_LEFT -> 58
    KeyEvent.KEYCODE_ALT_RIGHT -> 61
    KeyEvent.KEYCODE_META_LEFT -> 55
    KeyEvent.KEYCODE_META_RIGHT -> 54
    KeyEvent.KEYCODE_MOVE_HOME -> 115
    KeyEvent.KEYCODE_MOVE_END -> 119
    KeyEvent.KEYCODE_PAGE_UP -> 116
    KeyEvent.KEYCODE_PAGE_DOWN -> 121
    KeyEvent.KEYCODE_COMMA -> 43
    KeyEvent.KEYCODE_PERIOD -> 47
    KeyEvent.KEYCODE_SLASH -> 44
    KeyEvent.KEYCODE_BACKSLASH -> 42
    KeyEvent.KEYCODE_SEMICOLON -> 41
    KeyEvent.KEYCODE_APOSTROPHE -> 39
    KeyEvent.KEYCODE_MINUS -> 27
    KeyEvent.KEYCODE_EQUALS -> 24
    KeyEvent.KEYCODE_GRAVE -> 50
    KeyEvent.KEYCODE_LEFT_BRACKET -> 33
    KeyEvent.KEYCODE_RIGHT_BRACKET -> 30
    else -> -1
}
fun modifiers(meta: Int): Int {
    val normalized = KeyEvent.normalizeMetaState(meta)
    return (if (normalized and KeyEvent.META_SHIFT_ON != 0) SHIFT else 0) or
        (if (normalized and KeyEvent.META_CTRL_ON != 0) CTRL else 0) or
        (if (normalized and KeyEvent.META_ALT_ON != 0) OPTION else 0) or
        (if (normalized and KeyEvent.META_META_ON != 0) CMD else 0)
}
fun Stream.physical(e: KeyEvent): Boolean {
    if (!ready || !control || e.action !in 0..1) return false
    val code = appleCode(e.keyCode)
    if (code < 0) return false
    val down = e.action == KeyEvent.ACTION_DOWN
    val flags = modifiers(e.metaState)
    if (code in 54..62) {
        val mask = when(code) {54,55->CMD;56,60->SHIFT;58,61->OPTION;else->CTRL}
        event(6,code=code,flags=if(down) flags or mask else flags and mask.inv(),n=if(down)1 else 0)
    } else {
        val ch = e.unicodeChar
        val text = if (ch>=32 && ch<=0x10ffff && ch!=127 && (flags and (CMD or CTRL or OPTION))==0)
            String(Character.toChars(ch)) else ""
        event(if(down)4 else 5,code=code,flags=flags,n=if(down && e.repeatCount>0)1 else 0,text=text)
    }
    return true
}
