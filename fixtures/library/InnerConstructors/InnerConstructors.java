import parts.Kit;

public class InnerConstructors extends Kit {
    class Named extends Part {
        Named() {
            super(names());
        }
    }

    void inherited() {
        System.out.println(new Part(names()).kind);
        System.out.println(new Part(sizes()).kind);
        System.out.println(new Named().kind);
    }

    public static void main(String[] args) {
        InnerConstructors kit = new InnerConstructors();
        kit.inherited();

        Kit other = new Kit();
        System.out.println(other.new Part(5).kind);
        other.new Part(Kit.names()).new Label(1, 4);
        other.new Set(other);
        other.new Set(kit, Kit.names(), Kit.names());

        Kit.Part part = other.new Part(Kit.names()) {
            public String toString() {
                return "anonymous " + kind;
            }
        };
        System.out.println(part);
    }
}
