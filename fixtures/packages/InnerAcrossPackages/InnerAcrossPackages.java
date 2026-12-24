import shelves.Shelf;

public class InnerAcrossPackages extends Shelf {
    class Crate extends Box {
        Crate() {
            super(5);
        }

        protected String label() {
            return "crate " + content + " " + super.label();
        }
    }

    class Cover extends Lid {
        int twice() {
            return 2 * covered();
        }
    }

    static class Loose extends Shelf.Box {
        Loose(Shelf shelf) {
            shelf.same().super(7);
        }
    }

    public static void main(String[] args) {
        InnerAcrossPackages here = new InnerAcrossPackages();
        System.out.println(here.new Crate());
        System.out.println(here.new Box(1));
        System.out.println(here.new Cover().twice());
        Shelf shelf = new Shelf();
        System.out.println(new Loose(shelf));
        Shelf.Box box = shelf.new Box(9);
        System.out.println(box);
        System.out.println(shelf.new Lid(3) {
        }.covered());
    }
}
