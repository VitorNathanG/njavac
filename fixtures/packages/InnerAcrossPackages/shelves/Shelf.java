package shelves;

public class Shelf {
    protected int size = 2;

    public class Box {
        protected int content = size;

        public Box(int extra) {
            content += extra;
            size++;
        }

        protected String label() {
            return "box " + content + " of " + size;
        }

        public String toString() {
            return label();
        }
    }

    protected class Lid {
        public Lid() {
        }

        protected Lid(int more) {
            size += more;
        }

        public int covered() {
            return size * 100;
        }
    }

    public Shelf same() {
        return this;
    }
}
