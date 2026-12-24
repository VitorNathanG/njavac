package shape;

public class Shape implements Cloneable {
    protected static int created;
    protected static final String KIND = "shape";
    protected final int sides = 4;
    protected int width = 3;
    protected long area = 1L << 40;
    protected double scale = 1.5;
    protected byte tag = 120;
    protected boolean visible;
    protected String name = "s";
    protected int[] points = {1, 2, 3};

    public Shape() {
        created++;
    }

    protected int size() {
        return width * 10;
    }

    protected long size(long factor, double offset, int extra) {
        return area * factor + (long) offset + extra;
    }

    protected static String describe(String text) {
        return "<" + text + ">";
    }

    protected Object copy() throws CloneNotSupportedException {
        return clone();
    }

    protected void fail(int code) throws java.io.IOException {
        throw new java.io.IOException("code " + code);
    }
}
