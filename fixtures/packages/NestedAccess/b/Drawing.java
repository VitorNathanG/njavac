package b;

import a.Shapes;

public class Drawing extends Shapes {
    // A subclass in another package uses the protected members of the class and of the
    // member class that it inherits.
    public static class Copy extends Sketch {
        public String twice(Copy other) {
            return draw() + ", " + other.draw() + ", " + other.lines;
        }
    }

    public static int count() {
        return drawn;
    }
}
