public class ObjectsConcatOrder {
    int n;

    public String toString() {
        System.out.print("<" + n + ">");
        return n == 3 ? null : "v" + n;
    }

    ObjectsConcatOrder bump() {
        n++;
        return this;
    }

    String late() {
        n += 10;
        return "late";
    }

    public static void main(String[] args) {
        ObjectsConcatOrder x = new ObjectsConcatOrder();
        System.out.println("" + x + x.bump() + x.bump());
        System.out.println(x + " " + (x.n = 5) + x + x.late() + x);
        x.n = 3;
        System.out.println("null:" + x + "," + x);
        String s = "s";
        s += x;
        s += x + "," + x.bump();
        System.out.println(s);
        Object o = x;
        o += "-" + x.bump();
        System.out.println(o);
        Object[] cells = {x.bump(), null};
        cells[0] += "+" + x.bump();
        cells[1] += "+" + x.bump();
        System.out.println(cells[0] + " " + cells[1]);

        // An array is converted as an `Object`, never as its characters.
        char[] none = null;
        char[] letters = {'x', 'y'};
        System.out.println("a" + none);
        System.out.println(("" + letters).equals("xy") + " " + ("" + letters).equals(letters.toString()));
        s = "";
        s += letters;
        System.out.println(s.equals("xy") + " " + s.equals(letters.toString()));
        s += none;
        System.out.println(s.equals(letters.toString() + "null"));
        System.out.println(1 + 2 + "a" + 1L + 'c' + x + 2.5 + null + true + x.bump().n);
    }
}
