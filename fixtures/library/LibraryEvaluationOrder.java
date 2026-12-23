public class LibraryEvaluationOrder {
    static StringBuilder shared = new StringBuilder("s");
    StringBuilder field = new StringBuilder("f");

    static StringBuilder next(String text) {
        System.out.print(text + " ");
        return shared.append(text);
    }

    static int at(int index) {
        System.out.print("at " + index + " ");
        return index;
    }

    public static void main(String[] args) {
        // The builder is converted before the next operand changes it.
        StringBuilder sb = new StringBuilder("a");
        System.out.println("" + sb + sb.append("b"));
        System.out.println(sb + "-" + sb.append("c") + '-' + sb.length() + sb);
        String s = "";
        s += sb + "|" + sb.append("d");
        System.out.println(s);
        s += sb;
        sb.append("e");
        s += sb.append("f");
        System.out.println(s);
        Object o = sb;
        o += "/" + sb.append("g");
        System.out.println(o);

        System.out.println(next("x").insert(at(0), next("y").length()).charAt(at(1)));
        System.out.println(next("z").substring(at(1), at(3)));
        LibraryEvaluationOrder[] all = {new LibraryEvaluationOrder()};
        all[at(0)].field.append(all[0].field.append(1).length()).append(at(5));
        System.out.println(all[0].field);
        System.out.println(Math.max(at(1), at(2)) + Math.min(at(3), at(4)));
        next("last").append(1).toString();
        System.out.println(shared);
        System.out.flush();
    }
}
