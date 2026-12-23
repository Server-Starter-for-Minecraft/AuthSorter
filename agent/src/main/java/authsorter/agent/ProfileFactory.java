package authsorter.agent;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.UUID;

/**
 * Builds authlib objects reflectively through the class loader that loaded the session
 * service, so the agent works no matter which loader/module layer owns authlib.
 * Supports authlib 7+ (records: GameProfile(UUID,String,PropertyMap), services.ProfileResult)
 * with a fallback for the older mutable GameProfile.
 */
final class ProfileFactory {
    private ProfileFactory() {}

    static Object create(ClassLoader cl, UUID uuid, String name, String[] textures) throws ReflectiveOperationException {
        Class<?> gpC = Class.forName("com.mojang.authlib.GameProfile", false, cl);
        Class<?> pmC = Class.forName("com.mojang.authlib.properties.PropertyMap", false, cl);
        Class<?> propC = Class.forName("com.mojang.authlib.properties.Property", false, cl);
        Class<?> prC;
        try {
            prC = Class.forName("com.mojang.authlib.services.ProfileResult", false, cl);
        } catch (ClassNotFoundException e) {
            prC = Class.forName("com.mojang.authlib.yggdrasil.ProfileResult", false, cl);
        }
        Object prop = textures == null ? null
                : propC.getConstructor(String.class, String.class, String.class).newInstance("textures", textures[0], textures[1]);

        Object profile;
        Constructor<?> recordCtor = null;
        try {
            recordCtor = gpC.getConstructor(UUID.class, String.class, pmC);
        } catch (NoSuchMethodException ignored) {
        }
        if (recordCtor != null) {
            Object map;
            Class<?> mmC = Class.forName("com.google.common.collect.ImmutableMultimap", false, cl);
            if (prop != null) map = mmC.getMethod("of", Object.class, Object.class).invoke(null, "textures", prop);
            else map = mmC.getMethod("of").invoke(null);
            Object pm = pmC.getConstructor(Class.forName("com.google.common.collect.Multimap", false, cl)).newInstance(map);
            profile = recordCtor.newInstance(uuid, name, pm);
        } else {
            profile = gpC.getConstructor(UUID.class, String.class).newInstance(uuid, name);
            if (prop != null) {
                Object pm = gpC.getMethod("getProperties").invoke(profile);
                Method put = pm.getClass().getMethod("put", Object.class, Object.class);
                put.invoke(pm, "textures", prop);
            }
        }
        return prC.getConstructor(gpC).newInstance(profile);
    }
}
