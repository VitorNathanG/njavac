public class IntersectionWithInaccessiblePart {
    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new p.Left() : new p.Right()).text());
    }
}
