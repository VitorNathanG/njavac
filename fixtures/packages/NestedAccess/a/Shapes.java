package a;

public class Shapes {
    protected static int drawn = 1;

    public static class Square extends Named {
        public static final int CORNERS = 4;

        public Square() {
            super("square");
        }

        public static class Side {
            public String toString() {
                return "side of a square";
            }
        }
    }

    // Its public method is reached through a subclass.
    static class Named {
        private final String name;

        Named(String name) {
            this.name = name;
        }

        public String name() {
            return name;
        }
    }

    protected static class Sketch {
        protected String lines = "sketch " + drawn;

        public Sketch() {
        }

        protected String draw() {
            drawn++;
            return lines;
        }
    }

    public interface Visitor {
        int LIMIT = 6;

        String visit(Square square);
    }
}
