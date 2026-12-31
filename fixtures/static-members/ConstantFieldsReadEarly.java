/** Constants that use those around them, and a blank field that is read too early. */
public class ConstantFieldsReadEarly {
    static final int BLANK;
    static final int AFTER_BLANK = ReadsBlank.NEXT + 1;

    static {
        BLANK = local();
    }

    static int local() {
        final int three = 3;
        final String word = "w";
        class Local {
            static final int NINE = 9;
            final int sum = three + NINE;
            final String text = word + sum;

            class Inner {
                final int twice = sum * 2 + three;
                static final int TEN = NINE + 1;
            }

            Object anonymous() {
                return new Object() {
                    final int more = sum + three;

                    public String toString() {
                        return text + more;
                    }
                };
            }
        }
        Local local = new Local();
        System.out.println(local.sum + " " + local.text + " " + local.new Inner().twice);
        System.out.println(Local.Inner.TEN + " " + local.anonymous());
        return local.sum;
    }

    final int four = 4;
    final String name = "o" + four;
    int plain = 6;

    class OfInstance {
        final int five = four + 1;
        final String text = name + five;
        final int seven = plain + 1;
    }

    public static void main(String[] args) {
        OfInstance object = new ConstantFieldsReadEarly().new OfInstance();
        System.out.println(object.five + " " + object.text + " " + object.seven);
        final int eight = 8;
        System.out.println(new ConstantFieldsReadEarly().new OfInstance() {
            final int sum = five + eight;
            static final int TEN = 9 + 1;

            class Member {
                final int more = sum + TEN;
            }

            public String toString() {
                return sum + " " + TEN + " " + new Member().more;
            }
        });
        System.out.println(BLANK + " " + AFTER_BLANK);
    }
}

class ReadsBlank {
    static final int NEXT = ConstantFieldsReadEarly.BLANK + 1;
}
