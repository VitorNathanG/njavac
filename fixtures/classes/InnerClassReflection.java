import java.io.Serializable;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;
import java.util.Arrays;
import java.util.Map;

public class InnerClassReflection {
    int value = 1;

    class InInitializer {
        int own = value;

        InInitializer(final int first, long second, Map<String, ?> third) {
        }
    }

    class InConstructor {
        InConstructor(int first, final String[] second) {
            value += first + second.length;
        }
    }

    private class Hidden {
        Hidden(final double first) {
        }

        int read() {
            return value;
        }
    }

    protected class Stored implements Serializable {
    }

    public class Level {
        final class Deep {
            int read() {
                return value;
            }

            static class Fixed {
                class Inner {
                    Object fixed() {
                        return Fixed.this;
                    }
                }
            }
        }
    }

    class Named {
        InnerClassReflection this$0 = null;

        Object outer() {
            return InnerClassReflection.this;
        }
    }

    static void show(Class type) {
        System.out.println(type.getSimpleName() + " " + Modifier.toString(type.getModifiers())
                + " " + type.isMemberClass() + " " + type.getDeclaringClass().getSimpleName()
                + " " + type.getNestHost().getSimpleName());
        Field[] fields = type.getDeclaredFields();
        for (int i = 0; i < fields.length; i++) {
            System.out.println("  " + fields[i] + " " + fields[i].isSynthetic());
        }
        Constructor[] constructors = type.getDeclaredConstructors();
        for (int i = 0; i < constructors.length; i++) {
            System.out.println("  " + constructors[i]);
            System.out.println(Arrays.toString(constructors[i].getGenericParameterTypes()));
            Parameter[] parameters = constructors[i].getParameters();
            for (int k = 0; k < parameters.length; k++) {
                Parameter it = parameters[k];
                System.out.println("    " + it.getType() + " " + it.getName() + " "
                        + it.isNamePresent() + " " + it.isImplicit() + " " + it.isSynthetic());
            }
        }
    }

    public static void main(String[] args) {
        show(InInitializer.class);
        show(InConstructor.class);
        show(Hidden.class);
        show(Stored.class);
        show(Level.class);
        show(Level.Deep.class);
        show(Level.Deep.Fixed.class);
        show(Level.Deep.Fixed.Inner.class);
        show(Named.class);
    }
}
