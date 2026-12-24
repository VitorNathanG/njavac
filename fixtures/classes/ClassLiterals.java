import java.io.Serializable;
import java.util.Map;

interface LiteralOwner {
    Class KIND = LiteralOwner.class;
}

class LoadedLate {
    static {
        System.out.println("LoadedLate is initialized");
    }

    static final int CONSTANT = 7;
    static int value = 1;
}

public class ClassLiterals implements LiteralOwner {
    static final Class FIRST = ClassLiterals.class;
    final Class second = Map.Entry.class;

    static void show(Object value) {
        System.out.println("object " + value);
    }

    static void show(Class type) {
        System.out.println("class " + type.getName() + " " + type.isPrimitive() + type.isArray() + type.isInterface());
    }

    static Class pick(boolean first) {
        return first ? int.class : String[].class;
    }

    static void primitives() {
        show(boolean.class);
        show(byte.class);
        show(char.class);
        show(short.class);
        show(int.class);
        show(long.class);
        show(float.class);
        show(double.class);
        show(void.class);
    }

    static void arrays() {
        show(boolean[].class);
        show(double[][].class);
        show(String[].class);
        show(java.lang.Object[][][].class);
        show(ClassLiterals[].class);
        show(Map.Entry[].class);
    }

    static void statements(int String) {
        for (int.class.getName(); String < 2; void.class.getName()) {
            String++;
            int[].class.getName();
            java.lang.String.class.getName();
        }
        System.out.println(String.class + " " + String);
    }

    static boolean isText(Object value) {
        return String.class.isInstance(value) && value != String.class;
    }

    public static void main(String[] args) {
        primitives();
        arrays();
        statements(0);
        show(KIND);
        show(FIRST);
        show(new ClassLiterals().second);
        show((Object) long[].class);
        Class[] types = {int.class, ClassLiterals.class, null, pick(true), pick(false)};
        for (int i = 0; i < types.length; i++) {
            System.out.println(types[i] == null ? "none" : types[i].getName());
        }
        Serializable shared = args.length == 0 ? Integer.class : null;
        System.out.println("shared: " + shared + '.' + LoadedLate.CONSTANT);
        System.out.println(isText("a") + " " + isText(types) + " " + isText(String.class));
        System.out.println(LoadedLate.class.getName());
        System.out.println(LoadedLate[].class.getName());
        System.out.println(LoadedLate.value);
        System.out.println(ClassLiterals.class.isAssignableFrom(LiteralOwner.class));
        System.out.println(LiteralOwner.class.isAssignableFrom(ClassLiterals.class));
        System.out.println(boolean[][].class.getInterfaces().length);
        if (void.class instanceof Object) {
            System.out.println(Void.class.getName().length());
        }
    }
}
