public class QualifiedSuper {
    static class Greeter {
        int calls;

        String greet(String name) {
            calls++;
            return "hello " + name;
        }

        private String secret() {
            return "secret";
        }

        static String shared() {
            return "shared";
        }

        public String toString() {
            return "Greeter";
        }
    }

    interface Named {
        default String title() {
            return "title";
        }
    }

    static class Titled extends Greeter implements Named {}

    static class Loud extends Titled {
        int calls = 100;

        String greet(String name) {
            return super.greet(name) + "!";
        }

        public String title() {
            return "TITLE";
        }

        public String toString() {
            return "Loud";
        }

        String own() {
            return Loud.super.greet("own") + Loud.super.calls;
        }

        class Inner {
            String all() {
                return Loud.super.greet("inner") + " " + Loud.this.greet("this") + " " + greet("simple")
                        + " " + Loud.super.title() + " " + title() + " " + Loud.super.toString();
            }

            String fields() {
                Loud.super.calls *= 10;
                return Loud.super.calls++ + " " + Loud.super.calls + " " + calls + " " + Loud.super.shared();
            }

            class Deeper extends Greeter {
                String greet(String name) {
                    return "deeper";
                }

                String both() {
                    return Loud.super.greet("a") + Deeper.super.greet("b") + super.greet("c") + greet("d");
                }
            }
        }

        Object local(int number) {
            return new Object() {
                public String toString() {
                    return Loud.super.greet("anonymous " + number);
                }
            };
        }
    }

    static class Quiet extends Loud {
        String greet(String name) {
            return "quiet";
        }
    }

    static class Hidden extends Greeter {
        class Inner {
            boolean isSame(Object other) {
                return Hidden.super.equals(other);
            }

            String hidden() {
                return Hidden.super.secret();
            }

            boolean hasHash() {
                return Hidden.super.hashCode() == Hidden.this.hashCode();
            }
        }
    }

    public static void main(String[] args) {
        Loud loud = new Loud();
        System.out.println(loud.own());
        Loud.Inner inner = loud.new Inner();
        System.out.println(inner.all());
        System.out.println(inner.fields());
        System.out.println(inner.new Deeper().both());
        System.out.println(loud.local(3));
        System.out.println(new Quiet().new Inner().all());
        Hidden hidden = new Hidden();
        System.out.println(hidden.new Inner().isSame(hidden));
        System.out.println(hidden.new Inner().isSame(loud));
        System.out.println(hidden.new Inner().hasHash());
        System.out.println(hidden.new Inner().hidden());
    }
}
