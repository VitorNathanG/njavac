import java.io.IOException;

interface LocalClassesTask {
    int run(int value);

    default LocalClassesTask twice() {
        class Twice implements LocalClassesTask {
            public int run(int value) {
                return LocalClassesTask.this.run(LocalClassesTask.this.run(value));
            }
        }
        return new Twice();
    }
}

public class LocalClasses {
    private int calls;
    static final LocalClassesTask NEGATE;

    static {
        class Negate implements LocalClassesTask {
            public int run(int value) {
                return -value;
            }
        }
        NEGATE = new Negate();
    }

    static class Announcing {
        Announcing() {
            System.out.println(describe());
        }

        String describe() {
            return "nothing";
        }
    }

    LocalClassesTask adder(int amount, long wide, String label) {
        class Adder implements LocalClassesTask {
            final int start = amount;

            public int run(int value) {
                calls++;
                System.out.println(label + wide);
                return start + value;
            }
        }
        class Loud extends Adder {
            public int run(int value) {
                return super.run(value) * amount;
            }
        }
        return amount > 2 ? new Loud() : new Adder();
    }

    static void announce(final String text, double number) {
        class Text extends Announcing {
            // The value is there although the superclass constructor calls this method.
            String describe() {
                return text + number;
            }
        }
        new Text();
    }

    static int factorial(int start) {
        class Step {
            final int value;

            Step(int value) {
                this.value = value;
            }

            Step() {
                this(start);
            }

            int product() {
                return value <= 1 ? start : value * new Step(value - 1).product();
            }
        }
        return new Step().product();
    }

    int nested(int first) {
        class Outer {
            int second = first + 1;

            int sum(int third) {
                class Inner {
                    int sum() {
                        calls++;
                        return first * 100 + second * 10 + third;
                    }

                    class Member {
                        int all() {
                            return sum() + first + third;
                        }
                    }
                }
                return new Inner().new Member().all();
            }
        }
        return new Outer().sum(3);
    }

    static String shadowed(int value) {
        class Middle {
            String read(String value) {
                class Last {
                    String read() {
                        return value + Middle.this.read();
                    }
                }
                return new Last().read();
            }

            int read() {
                return value;
            }
        }
        return new Middle().read("text ");
    }

    static String constants(int selected) {
        final int one = 1;
        final String name = "name";
        interface Names {
            String PREFIX = "a " + "b";
            int COUNT = 5;
        }
        class Chooser {
            static final int TWO = 2;
            final int three = one + TWO;

            String choose() {
                switch (selected) {
                    case one:
                        return "one";
                    case one + TWO:
                        return name;
                    default:
                        return Names.PREFIX + Names.COUNT + three;
                }
            }
        }
        return new Chooser().choose();
    }

    static int blocks() {
        int total = 0;
        for (int index = 0; index < 3; index++) {
            int copy = index;
            class Counter {
                static int created;
                int value = copy;

                Counter() {
                    created++;
                }
            }
            total += new Counter().value * 10 + Counter.created;
        }
        switch (total) {
            case 0:
                class Zero {
                }
                break;
            default:
                class Zero extends Announcing {
                }
                new Zero();
        }
        return total;
    }

    static int rethrown() {
        try {
            throw new IOException("message");
        } catch (Exception caught) {
            class Thrower {
                void run() throws IOException {
                    throw caught;
                }
            }
            try {
                new Thrower().run();
            } catch (IOException again) {
                return again == caught ? 1 : 2;
            }
        }
        return 3;
    }

    int cleanedUp(boolean fails) {
        int result = 0;
        try {
            if (fails) {
                throw new IllegalStateException("failed");
            }
            result = 1;
        } catch (IllegalStateException failure) {
            result = 2;
        } finally {
            int before = result;
            long wide = 40L;
            class Cleaner {
                long clean() {
                    return before + wide + calls;
                }
            }
            result = (int) new Cleaner().clean();
        }
        return result;
    }

    static class Closing implements AutoCloseable {
        public void close() {
            System.out.println("closed");
        }
    }

    static void resources(final Closing outer) {
        try (Closing inner = new Closing()) {
            class User {
                void use() {
                    try (outer) {
                        System.out.println(inner != outer);
                    }
                }
            }
            new User().use();
        }
    }

    void enclosing(LocalClasses other) {
        class Counting {
            int count() {
                return calls;
            }
        }
        class Explicit extends Counting {
            Explicit(LocalClasses instance) {
                instance.super();
            }
        }
        try {
            System.out.println(new Explicit(other).count());
        } catch (NullPointerException missing) {
            System.out.println("no instance");
        }
    }

    static int arrays(int[] values, int[][] deep) {
        class Sum {
            void run() {
                for (int index = 0; index < values.length; index++) {
                    values[0] += deep[0][index]++;
                }
            }
        }
        new Sum().run();
        new Sum().run();
        return values[0];
    }

    abstract static class Shape {
        abstract int area();
    }

    LocalClasses(int side) {
        class Square extends Shape {
            int area() {
                return side * side + calls;
            }
        }
        calls = 1;
        System.out.println(new Square().area());
    }

    {
        int initial = 7;
        class Initial {
            int read() {
                return initial + calls;
            }
        }
        System.out.println(new Initial().read());
    }

    public static void main(String[] args) {
        LocalClasses object = new LocalClasses(4);
        System.out.println(NEGATE.run(5));
        System.out.println(NEGATE.twice().run(6));
        System.out.println(object.adder(2, 9L, "two ").run(1));
        System.out.println(object.adder(3, 8L, "three ").twice().run(1));
        announce("number ", 1.5);
        System.out.println(factorial(5));
        System.out.println(object.nested(1));
        System.out.println(object.calls);
        System.out.println(shadowed(3));
        System.out.println(constants(1) + constants(3) + constants(4));
        System.out.println(blocks());
        System.out.println(rethrown());
        System.out.println(object.cleanedUp(false) + " " + object.cleanedUp(true));
        resources(new Closing());
        object.enclosing(object);
        object.enclosing(null);
        System.out.println(arrays(new int[] {1, 2}, new int[][] {{3, 4}}));
    }
}
