package io.kslive.myness

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class InvitationTest {
    private val key="e".repeat(64)
    private fun profile()=json("version" to 1,"host" to "192.168.10.5","port" to 38800,
        "ticket" to "b".repeat(64),"server" to key,"expires" to 1,"count" to 3)
    private fun machine(id:String=key)=json("key" to id,"label" to "Mac 1","model" to "book")
    private fun payload(vararg entries:JSONObject)=json("version" to 1, "op" to "installed","macs" to JSONArray(entries.toList()))
    @Test fun onlyNumericLocalEndpoint() {
        val invite=Invitation.parse(profile().toString())
        assertTrue(invite.expired)
        assertEquals(20,invite.id.length)
        for(field in listOf("127.0.0.1","example.com","169.254.0.2/","8.8.8.8","10.0.0.9:3333","192.168.5.0@10.0.2.2")) {
            assertThrows(IllegalArgumentException::class.java){ Invitation.parse(profile().put("host",field).toString()) }
        }
        for(field in listOf("server","ticket")) {
            assertThrows(IllegalArgumentException::class.java){ Invitation.parse(profile().put(field,"bad").toString()) }
        }
    }

    @Test fun mergeAuthenticatedListAndPreserveLocalNames() {
        val one=Peer(publicId(key),"Мой ноутбук","book",key)
        val v=payload(machine(),machine("c".repeat(64)),machine("2".repeat(64)))
        val list=mergeInvitation(listOf(one),v,3)
        assertEquals(one,list.first())
        assertEquals(3,list.size)
        assertEquals(list,mergeInvitation(list,v,3))
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(listOf(one.copy(key="3".repeat(64))),v,3) }
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(list,v,4) }
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(list,payload(machine(),machine()),2) }
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(list,payload(machine("0".repeat(64))),1) }
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(list,payload(machine().put("label","\u202edemo")),1) }
        assertThrows(IllegalArgumentException::class.java){ mergeInvitation(list,payload(machine()).put("op","catalog"),1) }
    }
}
