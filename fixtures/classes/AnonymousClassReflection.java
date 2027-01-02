import java.io.IOException;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;
import java.util.Arrays;
import java.util.List;

public class AnonymousClassReflection {
    static final Object IN_FIELD = new Object() {
    };
    final Object inInitializer;
    final Object inConstructor;

    {
        inInitializer = new Runnable() {
            public void run() {
            }
        };
    }

    static class Base {
        protected Base(int first, List<String> second) throws IOException, IllegalStateException {
        }
    }

    AnonymousClassReflection(long wide) throws IOException, ClassNotFoundException {
        inConstructor = new Base(1, null) {
            {
                if (wide > 5) {
                    throw new ClassNotFoundException();
                }
            }

            long read() {
                return wide;
            }
        };
    }

    Object inMethod(int[] numbers) {
        return new Object() {
            class Member {
            }

            Object inside() {
                return new Object() {
                    int read() {
                        return numbers.length;
                    }
                };
            }

            public String toString() {
                return "" + inside().equals(new Member());
            }
        };
    }

    static void show(String number) throws ClassNotFoundException {
        Class type = Class.forName("AnonymousClassReflection$" + number);
        System.out.println(type.getName() + " '" + type.getSimpleName() + "' "
                + type.getCanonicalName() + " " + Modifier.toString(type.getModifiers()) + " "
                + type.isAnonymousClass() + " " + type.isLocalClass() + " "
                + type.isMemberClass() + " "
                + type.getInterfaces().length + " " + type.getEnclosingClass() + " "
                + type.getDeclaringClass() + " " + type.getEnclosingMethod() + " "
                + type.getEnclosingConstructor() + " " + type.getNestHost() + " "
                + type.getDeclaredClasses().length);
        Constructor[] constructors = type.getDeclaredConstructors();
        for (int i = 0; i < constructors.length; i++) {
            System.out.println(constructors[i].toString().replaceAll("throws.*", ""));
            System.out.println(constructors[i].getExceptionTypes().length);
            System.out.println(Arrays.toString(constructors[i].getGenericParameterTypes()));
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

    public static void main(String[] args) throws IOException, ClassNotFoundException {
        AnonymousClassReflection object = new AnonymousClassReflection(2L);
        System.out.println(object.inInitializer != null && object.inConstructor != null);
        System.out.println(object.inMethod(new int[3]));
        show("1");
        show("2");
        show("3");
        show("4");
        show("4$1");
        show("4$Member");
        System.out.println(AnonymousClassReflection.class.getNestMembers().length);
        System.out.println(AnonymousClassReflection.class.getDeclaredClasses().length);
    }
}
