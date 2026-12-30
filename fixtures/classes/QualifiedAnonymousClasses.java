import java.io.IOException;

public class QualifiedAnonymousClasses {
    final String name;
    static QualifiedAnonymousClasses.Item inStatic = new QualifiedAnonymousClasses("static").new Item(1) {
        String text() {
            return "<" + super.text() + ">";
        }
    };
    Object inField = QualifiedAnonymousClasses.of("field").new Item(2) {
        public String toString() {
            return text() + " in " + QualifiedAnonymousClasses.this.name;
        }
    };

    QualifiedAnonymousClasses(String name) {
        this.name = name;
    }

    QualifiedAnonymousClasses(QualifiedAnonymousClasses other, int count) {
        this(other.new Item(count) {
            String text() {
                return super.text() + count;
            }
        }.text());
    }

    static QualifiedAnonymousClasses of(String name) {
        return new QualifiedAnonymousClasses(name);
    }

    QualifiedAnonymousClasses self() {
        return this;
    }

    class Item {
        int number;

        Item(int number) {
            this.number = number;
        }

        private Item(long number, String text) throws IOException {
            if (number < 0) {
                throw new IOException(text);
            }
            this.number = (int) number + text.length();
        }

        String text() {
            return name + number;
        }

        class Part {
            String part() {
                return "part of " + text();
            }
        }
    }

    abstract class Shape {
        abstract int area();

        String show() {
            return name + " " + area();
        }
    }

    private class Hidden {
        String hidden() {
            return "hidden " + name;
        }
    }

    static class Sub extends QualifiedAnonymousClasses {
        Sub() {
            super("sub");
        }

        class Item {
            String text() {
                return "other item of " + name;
            }
        }

        String own() {
            return self().new Shape() {
                int area() {
                    return 7;
                }
            }.show();
        }
    }

    String both(QualifiedAnonymousClasses other, int size) {
        String word = "w";
        return other.new Shape() {
            int side = size;

            int area() {
                return side * size;
            }

            String show() {
                return super.show() + " " + name + " " + word;
            }
        }.show();
    }

    String nested(QualifiedAnonymousClasses other) {
        return other.new Item(4) {
            String text() {
                return new QualifiedAnonymousClasses("deep").new Item(number + 1) {
                    String text() {
                        return super.text() + number + other.name;
                    }
                }.text();
            }
        }.text();
    }

    static String chain() {
        // The body gives `self` another type, and so another class `Item`.
        return new QualifiedAnonymousClasses("chain") {
            Sub self() {
                return new Sub();
            }
        }.self().new Item() {
            String text() {
                return super.text() + "!";
            }
        }.text();
    }

    static String member() {
        return of("member").new Item(6) {
            class Long extends Part {
                String part() {
                    return "long " + super.part();
                }
            }

            String made = new Long().part();
        }.made;
    }

    static String local(int seed) {
        class Counter {
            int next = seed;

            class Step {
                int step() {
                    return next += seed;
                }
            }
        }
        return "local " + new Counter().new Step() {
            int step() {
                return super.step() * 100 + seed;
            }
        }.step();
    }

    static String checked(long number) {
        try {
            return new QualifiedAnonymousClasses("checked").new Item(number, "four") {
            }.text();
        } catch (IOException e) {
            return "caught " + e.getMessage();
        }
    }

    static String inArgument(QualifiedAnonymousClasses first, QualifiedAnonymousClasses second) {
        // The constructor of `Item` takes a number that another class of the same kind gives.
        return first.new Item(second.new Item(3) {
            int twice = number * 2;
        }.twice) {
            String text() {
                return "argument " + super.text();
            }
        }.text();
    }

    static String declaredLater(QualifiedAnonymousClasses other) {
        return other.new Item(8) {
            class First extends Second {
                String word() {
                    return "first " + super.word();
                }
            }

            class Second extends Third {
            }

            class Third {
                String word() {
                    return "third " + number;
                }
            }

            String made = new First().word();
        }.made;
    }

    static String declaredInside(QualifiedAnonymousClasses other) {
        return other.new Item(9) {
            class Inner {
                int own = number + 1;
            }

            String text() {
                return "inside " + this.new Inner() {
                    int sum = own + number;
                }.sum;
            }
        }.text();
    }

    static String bridge(QualifiedAnonymousClasses other) {
        Copy copy = other.new Copy() {
            Sub copy() {
                return new Sub();
            }
        };
        return copy.copy().name;
    }

    class Copy {
        QualifiedAnonymousClasses copy() {
            return QualifiedAnonymousClasses.this;
        }
    }

    static int fail(int number) throws IOException {
        if (number > 0) {
            throw new IOException("body " + number);
        }
        return number;
    }

    static String bodyThrows(QualifiedAnonymousClasses other, int number) {
        try {
            return "value " + other.new Item(1) {
                int value = fail(number);
            }.value;
        } catch (IOException e) {
            return "caught " + e.getMessage();
        }
    }

    static String fields(QualifiedAnonymousClasses other) {
        return other.new Item(2) {
            int first = 10;
            final int second = LaterFields.FOURTH / 2;
            LaterFields later = new LaterFields();

            String text() {
                later.third += first;
                return first + " " + second + " " + later.third + " " + LaterFields.FOURTH;
            }
        }.text();
    }

    static int argument() {
        System.out.println("argument");
        return 1;
    }

    static QualifiedAnonymousClasses missing() {
        System.out.println("qualifier");
        return null;
    }

    public static void main(String[] args) {
        System.out.println(inStatic.text());
        QualifiedAnonymousClasses object = new QualifiedAnonymousClasses("own");
        System.out.println(object.inField);
        System.out.println(new QualifiedAnonymousClasses(object, 3).name);
        System.out.println(object.both(of("other"), 5));
        System.out.println(object.nested(of("outer")));
        System.out.println(chain());
        System.out.println(new Sub().own());
        System.out.println(member());
        System.out.println(local(3));
        System.out.println(checked(5));
        System.out.println(checked(-5));
        System.out.println(object.new Hidden() {
        }.hidden());
        System.out.println(inArgument(of("a"), of("b")));
        System.out.println(declaredLater(object));
        System.out.println(declaredInside(object));
        System.out.println(bridge(object));
        System.out.println(bodyThrows(object, 0));
        System.out.println(bodyThrows(object, 2));
        System.out.println(fields(object));
        try {
            missing().new Item(argument()) {
            };
        } catch (NullPointerException e) {
            System.out.println("no item");
        }
    }
}

class LaterFields {
    int third = 30;
    static final int FOURTH = 40;
}
