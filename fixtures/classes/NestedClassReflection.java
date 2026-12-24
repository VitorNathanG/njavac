import java.lang.reflect.Modifier;
import java.util.Arrays;

public class NestedClassReflection {
    static class Plain {
        static class Deep {
        }
    }

    private static class Hidden {
    }

    protected static final class Kept {
    }

    public abstract static class Open {
    }

    interface Contract {
        class Implementation implements Contract {
        }
    }

    static void show(Class type) {
        Class outer = type.getDeclaringClass();
        String place = outer == null ? "top level" : "in " + outer.getName();
        System.out.println(type.getName() + " " + type.getSimpleName() + " "
                + type.getCanonicalName() + ", " + place + ", " + type.isMemberClass() + ", "
                + Modifier.toString(type.getModifiers()));
        System.out.println(type.getNestHost().getName() + " "
                + type.isNestmateOf(NestedClassReflection.class) + " "
                + (type.getEnclosingClass() == null));
    }

    static void members(Class type) {
        String[] declared = new String[type.getDeclaredClasses().length];
        for (int i = 0; i < declared.length; i++) {
            declared[i] = type.getDeclaredClasses()[i].getSimpleName();
        }
        Arrays.sort(declared);
        String names = "";
        for (int i = 0; i < declared.length; i++) {
            names += declared[i] + " ";
        }
        System.out.println(names + type.getNestMembers().length);
    }

    public static void main(String[] args) {
        show(NestedClassReflection.class);
        show(Plain.class);
        show(Plain.Deep.class);
        show(Hidden.class);
        show(Kept.class);
        show(Open.class);
        show(Contract.class);
        show(Contract.Implementation.class);
        show(NestedNeighbor.class);
        members(NestedClassReflection.class);
        members(Plain.class);
        members(Contract.class);
        members(NestedNeighbor.class);
    }
}

class NestedNeighbor {
}
