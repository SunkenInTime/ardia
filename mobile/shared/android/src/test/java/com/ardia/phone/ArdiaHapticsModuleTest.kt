package com.ardia.phone

import expo.modules.kotlin.AppContext
import expo.modules.kotlin.modules.Module
import java.lang.ref.Reference
import java.lang.ref.WeakReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ArdiaHapticsModuleTest {
    @Test
    fun registersTheHapticVoiceAndItsMethods() {
        val unsafe = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe").apply { isAccessible = true }.get(null)
        val appContext = unsafe.javaClass.getMethod("allocateInstance", Class::class.java).invoke(unsafe, AppContext::class.java) as AppContext
        val module = ArdiaHapticsModule()
        Module::class.java.getDeclaredField("_appContextHolder").apply { isAccessible = true }.set(module, WeakReference(appContext))

        val definition = module.definition()
        Reference.reachabilityFence(appContext)

        assertEquals("ArdiaPhoneHaptics", definition.name)
        assertTrue(definition.syncFunctions.keys.containsAll(listOf("voice", "fire", "prepare")))
        val voice = definition.classData.single { it.name == "HapticVoice" }
        assertTrue(voice.objectDefinition.syncFunctions.keys.containsAll(listOf("fire", "prepare")))
    }
}
