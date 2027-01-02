import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;
import java.util.Arrays;
import java.util.List;

public class LocalClassReflection {
    static final Class IN_INITIALIZER;

    static {
        class Early {
        }
        IN_INITIALIZER = Early.class;
    }

    final Class inConstructor;

    LocalClassReflection(long wide) {
        class Early {
            List<Early> others;

            Early(final int own, List<Integer> numbers) {
            }

            long read() {
                return wide;
            }
        }
        inConstructor = Early.class;
    }

    Class inMethod(String text, final int[] numbers) {
        abstract class Base {
        }
        show(Base.class);
        final class Local extends Base {
            class Member {
                interface Fixed {
                }
            }

            Object member() {
                return new Member();
            }

            String read() {
                return text + numbers.length;
            }
        }
        return Local.class;
    }

    static Class interfaceClass() {
        interface Local {
            int VALUE = 1;

            void run();
        }
        return Local.class;
    }

    static void show(Class type) {
        System.out.println(type.getName() + " " + type.getSimpleName() + " "
                + Modifier.toString(type.getModifiers()) + " " + type.isLocalClass() + " "
                + type.isMemberClass() + " " + type.getEnclosingClass() + " "
                + type.getDeclaringClass() + " " + type.getEnclosingMethod() + " "
                + type.getEnclosingConstructor() + " " + type.getNestHost() + " "
                + type.getDeclaredClasses().length);
        Constructor[] constructors = type.getDeclaredConstructors();
        for (int i = 0; i < constructors.length; i++) {
            System.out.println(constructors[i]);
            Parameter[] parameters = constructors[i].getParameters();
            for (int j = 0; j < parameters.length; j++) {
                System.out.println(parameters[j].getType());
            }
        }
        Field[] fields = type.getDeclaredFields();
        for (int i = 0; i < fields.length; i++) {
            System.out.println(fields[i] + " " + fields[i].isSynthetic());
        }
    }

    public static void main(String[] args) throws NoSuchFieldException {
        LocalClassReflection object = new LocalClassReflection(2L);
        show(IN_INITIALIZER);
        show(object.inConstructor);
        Constructor constructor = object.inConstructor.getDeclaredConstructors()[0];
        System.out.println(Arrays.toString(constructor.getGenericParameterTypes()));
        System.out.println(object.inConstructor.getDeclaredField("others").getGenericType());
        Class local = object.inMethod("text", new int[3]);
        show(local);
        show(local.getDeclaredClasses()[0]);
        show(interfaceClass());
        System.out.println(LocalClassReflection.class.getDeclaredClasses().length);
    }
}
