import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;

public class HiddenParameterFlags {
    class Member {
        Member(final int size) {
        }

        Object below() {
            return new Member(1) {
            };
        }
    }

    Object[] inInstance(int captured) {
        class Local {
            Local(final int size) {
            }

            int read() {
                return captured;
            }
        }
        return new Object[] {
            new Local(1),
            new Object() {
                int read() {
                    return captured;
                }
            },
            new Member(1) {
            },
            new HiddenParameterFlags().new Member(1) {
            },
            new Member(1).below(),
        };
    }

    static Object[] inStatic(int captured) {
        class Local {
            Local(final int size) {
            }

            int read() {
                return captured;
            }
        }
        return new Object[] {
            new Local(1),
            new HiddenParameterFlags().new Member(1) {
                int read() {
                    return captured;
                }
            },
        };
    }

    static void show(Object[] values) {
        for (Object value : values) {
            StringBuilder text = new StringBuilder(value.getClass().getName());
            for (Parameter it : value.getClass().getDeclaredConstructors()[0].getParameters()) {
                text.append(" [").append(it.getType().getSimpleName());
                text.append(it.isImplicit() ? " mandated" : "");
                text.append(it.isSynthetic() ? " synthetic" : "");
                text.append(Modifier.isFinal(it.getModifiers()) ? " final]" : "]");
            }
            System.out.println(text);
        }
    }

    public static void main(String[] args) {
        show(new HiddenParameterFlags().inInstance(1));
        show(inStatic(2));
        show(new Object[] {new HiddenParameterFlags().new Member(1)});
    }
}
