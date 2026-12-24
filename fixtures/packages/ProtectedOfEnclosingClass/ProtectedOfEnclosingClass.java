public class ProtectedOfEnclosingClass extends shape.Shape {
    protected int size() {
        return -1;
    }

    /** By simple name: the object is the enclosing instance. */
    class Simple {
        void run() {
            System.out.println(width + " " + area + " " + scale + " " + tag + " " + visible + " " + name);
            width = 5;
            System.out.println(width += 2);
            System.out.println(width++ + " " + ++width + " " + width-- + " " + --width);
            width <<= 3;
            width >>>= 1;
            width %= 10;
            System.out.println(width);
            System.out.println(area = 7);
            System.out.println(area *= 2.5);
            System.out.println(area++ + ++area);
            System.out.println(scale /= 4);
            tag += 10;
            System.out.println(tag++ + " " + tag);
            System.out.println(visible |= true);
            visible ^= visible;
            System.out.println(visible ? "seen" : "hidden");
            name += width + name;
            System.out.println(name += 'c');
            points[1] += 5;
            points[0]++;
            System.out.println(points[0] + points[1] + points.length);
            points = new int[] {9};
            System.out.println(points[0]);
            System.out.println(sides + KIND);
            System.out.println(size() + " " + size(2, 3.5, 4));
            created += 10;
            System.out.println(describe("n" + created++) + created);
        }
    }

    /** Through an expression, from a class without an enclosing instance. */
    static class Selected {
        static ProtectedOfEnclosingClass next(ProtectedOfEnclosingClass object) {
            System.out.println("object");
            return object;
        }

        static int operand() {
            System.out.println("operand");
            return 4;
        }

        static void run(ProtectedOfEnclosingClass object, ProtectedOfEnclosingSubclass square) throws Exception {
            next(object).width = operand();
            next(object).width += operand();
            System.out.println(next(object).width++ + object.width);
            System.out.println(next(object).size(operand(), 1, 2));
            next(object).created += operand();
            System.out.println(next(object).created + next(object).describe("static"));
            System.out.println(square.width + " " + square.size() + " " + square.name);
            square.width = 8;
            System.out.println(square.width);
            System.out.println(((ProtectedOfEnclosingClass) object.clone()).width);
            System.out.println(((ProtectedOfEnclosingClass) object.copy()).width);
            try {
                next(null).width = operand();
            } catch (NullPointerException e) {
                System.out.println("no object to write");
            }
            try {
                System.out.println(next(null).size(operand(), 1, 2));
            } catch (NullPointerException e) {
                System.out.println("no object to call");
            }
            try {
                object.fail(3);
            } catch (java.io.IOException e) {
                System.out.println(e.getMessage());
            }
        }

        static String shared() {
            ProtectedOfEnclosingClass.created = 20;
            return describe(KIND) + ProtectedOfEnclosingClass.created + --created;
        }
    }

    /** With `super`, which selects the members of the superclass. */
    class Super extends shape.Shape {
        protected int width = 50;

        class Deep {
            int sum() {
                return ProtectedOfEnclosingClass.super.size() + ProtectedOfEnclosingClass.this.size()
                        + Super.super.size() + Super.this.size();
            }

            String fields() {
                ProtectedOfEnclosingClass.super.width = 60;
                Super.super.width += 70;
                return ProtectedOfEnclosingClass.super.width + " " + Super.super.width + " " + width;
            }

            String constants() {
                return ProtectedOfEnclosingClass.super.sides + ProtectedOfEnclosingClass.super.KIND
                        + ProtectedOfEnclosingClass.super.describe("super");
            }
        }
    }

    static String local() {
        class Local {
            String text() {
                return describe("local");
            }
        }
        return new Local().text() + new Object() {
            public String toString() {
                return describe("anonymous") + (created > 0);
            }
        };
    }

    static class First {
        final String text;

        First(String text) {
            this.text = text;
        }
    }

    class Arguments extends First {
        Arguments() {
            super(name + ProtectedOfEnclosingClass.super.width);
        }
    }

    public static void main(String[] args) throws Exception {
        ProtectedOfEnclosingClass object = new ProtectedOfEnclosingClass();
        object.new Simple().run();
        Selected.run(object, new ProtectedOfEnclosingSubclass());
        System.out.println(Selected.shared());
        Super.Deep deep = object.new Super().new Deep();
        System.out.println(deep.sum());
        System.out.println(deep.fields());
        System.out.println(deep.constants());
        System.out.println(local());
        System.out.println(object.new Arguments().text);
        shape.Shape anonymous = new shape.Shape() {
            class Inside {
                int twice() {
                    return width * 2;
                }
            }

            public String toString() {
                return "twice " + new Inside().twice();
            }
        };
        System.out.println(anonymous);
    }
}

class ProtectedOfEnclosingSubclass extends ProtectedOfEnclosingClass {
    protected int size() {
        return 16;
    }
}
