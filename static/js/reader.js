// The Read screen: open any web page and see exactly what a chat gets from it.
// app.js calls Reader.init( me ) once it knows who is signed in.
const Reader = {
	url: "",
	cursor: null,

	init() {
		Dom.show( Dom.get( "reader-panel" ) , true );
		Dom.onSubmit( Dom.get( "reader-form" ) , ( event ) => this.open( event ) );
		Dom.onPress( Dom.get( "reader-more" ) , () => this.more() );
	},

	query( path , values ) {
		return `/api/pages/${path}?${new URLSearchParams( values )}`;
	},

	async open( event ) {
		event.preventDefault();
		const values = { url: Dom.get( "reader-url" ).value.trim() };
		if ( Dom.get( "reader-whole" ).checked ) values.whole_page = "true";
		if ( Dom.get( "reader-refresh" ).checked ) values.refresh = "true";
		const page = await Api.request( this.query( "open" , values ) );
		this.url = values.url;
		Dom.clear( Dom.get( "reader-text" ) );
		Dom.text( Dom.get( "reader-title" ) , page.title );
		const link = Dom.get( "reader-link" );
		link.setAttribute( "href" , page.url );
		Dom.text( link , page.url );
		this.outline( page.outline );
		this.add( page );
		Dom.show( Dom.get( "reader-result" ) , true );
	},

	async more() {
		this.add( await Api.request( this.query( "more" , { url: this.url , cursor: this.cursor } ) ) );
	},

	add( page ) {
		this.cursor = page.next_cursor;
		const facts = I18n.get( "reader.facts" )
			.replace( "{part}" , page.part )
			.replace( "{parts}" , page.parts )
			.replace( "{chars}" , page.total_chars.toLocaleString() )
			.replace( "{method}" , page.method );
		Dom.text( Dom.get( "reader-facts" ) , facts );
		const warnings = Dom.get( "reader-warnings" );
		Dom.clear( warnings );
		page.warnings.forEach( ( text ) => warnings.append( Dom.el( "li" , { text } ) ) );
		Dom.show( warnings.parentElement , page.warnings.length > 0 );
		Dom.get( "reader-text" ).append( Dom.el( "div" , { class: "reader-part text-break mb-3" , text: page.text } ) );
		Dom.show( Dom.get( "reader-more" ) , page.next_cursor !== null );
	},

	outline( rows ) {
		const list = Dom.get( "reader-outline" );
		Dom.clear( list );
		rows.forEach( ( row ) => list.append( Dom.el( "li" , { text: `${row.number}. ${row.title} (${row.chars.toLocaleString()})` } ) ) );
	},
};
