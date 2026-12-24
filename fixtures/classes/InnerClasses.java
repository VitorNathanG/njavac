public class InnerClasses {
    int count = 5;
    private long total = 1L << 40;
    static int created;
    final int limit = 9;
    String text = "a";
    int[] cells = {1, 2, 3};

    private int next() {
        return ++count;
    }

    static String mark(String name) {
        created++;
        return name + created;
    }

    int twice(int x) {
        return 2 * x;
    }

    class Middle {
        int count = 50;
        final String name = mark("middle");

        class Deep {
            int count = 500;
            int sum = count + Middle.this.count + InnerClasses.this.count;

            {
                total += sum;
            }

            String update() {
                InnerClasses.this.count += 3;
                Middle.this.count <<= 1;
                this.count--;
                int before = InnerClasses.this.count++ + next();
                total ^= before;
                text += name + limit;
                cells[InnerClasses.this.twice(1)] *= 7;
                return before + " " + total + " " + text + " " + cells[2] + " " + name;
            }

            int twice(long x) {
                return (int) InnerClasses.this.twice((int) x) + 1;
            }

            boolean same(InnerClasses outer) {
                return outer == InnerClasses.this && Middle.this == middle()
                        && this == Deep.this;
            }
        }

        Middle middle() {
            return this;
        }

        static int shared = 4;

        static int share() {
            return shared++ + created;
        }
    }

    class Extending extends InnerClasses {
        int own() {
            count = 1;
            InnerClasses.this.count = 2;
            return count * 10 + InnerClasses.this.count;
        }

        int unshared() {
            total = 7;
            return (int) total + (int) super.total;
        }
    }

    class Monitor {
        boolean held() {
            synchronized (InnerClasses.this) {
                return Thread.holdsLock(InnerClasses.this) && !Thread.holdsLock(this);
            }
        }
    }

    interface Shape {
        int area();

        default Shape self() {
            return Shape.this;
        }
    }

    class Square implements Shape {
        public int area() {
            return count * count;
        }
    }

    static class Holder {
        int value = 3;

        class Reader {
            int read() {
                return value + created;
            }
        }
    }

    public static void main(String[] args) {
        InnerClasses outer = new InnerClasses();
        Middle middle = outer.new Middle();
        Middle.Deep deep = middle.new Deep();
        System.out.println(deep.sum + " " + outer.total);
        System.out.println(deep.update());
        System.out.println(deep.update());
        System.out.println(deep.count + " " + middle.count + " " + outer.count);
        System.out.println(deep.twice(20L) + " " + deep.same(outer) + " "
                + deep.same(new InnerClasses()));
        System.out.println(Middle.share() + " " + Middle.share() + " " + Middle.shared);
        Extending extending = outer.new Extending();
        System.out.println(extending.own() + " " + outer.count);
        System.out.println(extending.unshared() + " " + outer.total);
        System.out.println(outer.new Monitor().held());
        Shape square = outer.new Square();
        System.out.println(square.area() + " " + (square.self() == square));
        System.out.println(new Holder().new Reader().read());
        System.out.println(extending.new Square().area() + " " + extending.new Middle().count);
    }
}
