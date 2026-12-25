public class OverrideAnnotation {
    interface Shape {
        int area();

        @Override
        String toString();

        default String describe() {
            return "shape " + area();
        }
    }

    static abstract class Base implements Shape {
        @Override
        public abstract int area();

        Object copy() {
            return "base";
        }
    }

    static class Square extends Base {
        final int side;

        Square(int side) {
            this.side = side;
        }

        public @Override final int area() {
            return side * side;
        }

        @java.lang.Override() String copy() {
            return "square " + side;
        }

        @Override
        public String describe() {
            return super.describe() + "!";
        }

        @Override public String toString() {
            return "Square";
        }
    }

    public static void main(String[] args) {
        Base square = new Square(3);
        System.out.println(square + " " + square.describe() + " " + square.copy());
        class Local {
            @Override
            protected Object clone() {
                return "clone";
            }
        }
        System.out.println(new Local().clone());
        Runnable task = new Runnable() {
            @Override
            public void run() {
                System.out.println("run");
            }
        };
        task.run();
    }
}
