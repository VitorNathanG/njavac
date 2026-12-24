import static a.Shapes.Square.CORNERS;
import static a.Shapes.Visitor;

import a.Shapes.*;
import a.Shapes.Square.Side;
import b.Drawing;

public class NestedAccess {
    static class Printer implements Visitor {
        public String visit(Square square) {
            return square.name() + " with " + CORNERS + " of " + LIMIT;
        }
    }

    public static void main(String[] args) {
        Visitor visitor = new Printer();
        System.out.println(visitor.visit(new Square()));
        System.out.println(new Side() + ", " + new a.Shapes.Square.Side());
        Drawing.Copy copy = new Drawing.Copy();
        System.out.println(copy.twice(new Drawing.Copy()) + " " + Drawing.count());
        // The member class of another package through the class that inherits it.
        Drawing.Square inherited = new Drawing.Square();
        System.out.println(inherited.name());
    }
}
